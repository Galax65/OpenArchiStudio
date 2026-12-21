//! Manage Links, as Revit's dialog lists them: every file the project reads from elsewhere, a tab for each kind, one row for
//! each file (as Revit lists a link's type, its instances under it), with the path the project keeps, whether it's relative
//! to the project's file, where it resolves, its status and the elements that place it.
//!
//! A link (a OpenArchiStudio project or an IFC) is never in the project's file, only its path; a CAD drawing and a scan are, so an
//! imported one is listed as `imported`, with no path to read again.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::ids::Id;
use crate::model::{Element, Model};

/// The tabs, in the order the dialog has them.
pub const KINDS: [&str; 7] = ["projects", "ifc", "cad", "pdf", "images", "clouds", "models"];

/// Their names, for an error.
pub const KIND_NAMES: &str = "projects, ifc, cad, pdf, images, clouds or models";

/// Where `path`, as the project keeps it, is: a relative one beside the project's file `project`, when it has one.
pub fn resolve(project: Option<&Path>, path: &str) -> PathBuf {
    let at = PathBuf::from(path);
    match (project.and_then(Path::parent), at.is_relative()) {
        (Some(dir), true) => dir.join(at),
        _ => at,
    }
}

/// The list for each tab `kind` names, or for every tab: `{projects: [row, …], ifc: […], …}`.
pub fn list(m: &Model, project: Option<&Path>, kind: Option<&str>) -> Value {
    let mut out = serde_json::Map::new();
    for k in KINDS.iter().filter(|k| kind.is_none_or(|want| want == **k)) {
        let rows = match *k {
            "projects" => links(m, project, false),
            "ifc" => links(m, project, true),
            "cad" => cads(m, project),
            "clouds" => clouds(m),
            "models" => models(m),
            "images" => images(m, project, false),
            "pdf" => images(m, project, true),
            _ => Vec::new(),
        };
        out.insert((*k).to_string(), Value::Array(rows));
    }
    Value::Object(out)
}

/// How a row names where its file is: the path kept, whether it's relative and where it resolves.
fn located(row: &mut Value, project: Option<&Path>, path: &str) -> PathBuf {
    let full = resolve(project, path);
    row["path"] = json!(path);
    row["path_type"] = json!(if Path::new(path).is_relative() { "relative" } else { "absolute" });
    row["resolved"] = json!(full.to_string_lossy());
    full
}

/// The links to projects, or with `ifc` to IFC files: one row for each file, its instances the links that read it.
fn links(m: &Model, project: Option<&Path>, ifc: bool) -> Vec<Value> {
    let mut files: Vec<(String, Vec<Id>, Vec<String>)> = Vec::new();
    for (id, e) in m.elements.iter() {
        let Element::Link(l) = e else { continue };
        let is_ifc = Path::new(&l.path).extension().is_some_and(|x| x.eq_ignore_ascii_case("ifc"));
        if is_ifc != ifc {
            continue;
        }
        match files.iter_mut().find(|(p, _, _)| *p == l.path) {
            Some((_, ids, names)) => {
                ids.push(*id);
                names.push(l.name.clone());
            }
            None => files.push((l.path.clone(), vec![*id], vec![l.name.clone()])),
        }
    }
    files
        .into_iter()
        .map(|(path, ids, names)| {
            let name = Path::new(&path).file_stem().map_or_else(|| path.clone(), |s| s.to_string_lossy().into_owned());
            let mut row = json!({"name": name, "instances": ids.len(), "ids": ids, "names": names});
            let full = located(&mut row, project, &path);
            let unloaded = ids.iter().any(|id| matches!(m.elements.get(*id), Some(Element::Link(l)) if l.unloaded));
            let status = if unloaded {
                "unloaded"
            } else if !full.is_file() {
                "not found"
            } else if m.loaded.contains_key(&path) {
                "loaded"
            } else {
                "not loaded"
            };
            row["status"] = json!(status);
            row
        })
        .collect()
}

/// The CAD drawings the project holds: a linked one by its file, an imported one by what it holds; their instances the
/// imports that place them.
fn cads(m: &Model, project: Option<&Path>) -> Vec<Value> {
    m.cads
        .iter()
        .map(|(name, cad)| {
            let ids: Vec<Id> = placing(m, |e| matches!(e, Element::CadImport(ci) if ci.cad == *name));
            let mut row = json!({"name": name, "source": cad.source(), "instances": ids.len(), "ids": ids, "path": null});
            let status = match cad.path() {
                None => "imported",
                Some(path) if located(&mut row, project, path).is_file() => "loaded",
                Some(_) => "not found",
            };
            row["status"] = json!(status);
            row
        })
        .collect()
}

/// The scans the project holds, and the point clouds that place them.
fn clouds(m: &Model) -> Vec<Value> {
    m.clouds
        .iter()
        .map(|(name, cloud)| {
            let ids: Vec<Id> = placing(m, |e| matches!(e, Element::PointCloud(pc) if pc.cloud == *name));
            json!({"name": name, "source": cloud.source(), "instances": ids.len(), "ids": ids, "path": null, "status": "imported"})
        })
        .collect()
}

/// The 3D models objects were made from, one row for each file: its objects and the components that place them.
fn models(m: &Model) -> Vec<Value> {
    let mut files: Vec<(String, Vec<String>)> = Vec::new();
    for (name, f) in m.objects.iter() {
        let Some(src) = &f.source else { continue };
        match files.iter_mut().find(|(p, _)| *p == src.path) {
            Some((_, names)) => names.push(name.clone()),
            None => files.push((src.path.clone(), vec![name.clone()])),
        }
    }
    files
        .into_iter()
        .map(|(path, objects)| {
            let ids = placing(m, |e| matches!(e, Element::Component(c) if objects.contains(&c.object)));
            let name = Path::new(&path).file_name().map_or_else(|| path.clone(), |s| s.to_string_lossy().into_owned());
            let mut row = json!({"name": name, "objects": objects, "instances": ids.len(), "ids": ids});
            let status = if located(&mut row, None, &path).is_file() { "loaded" } else { "not found" };
            row["status"] = json!(status);
            row
        })
        .collect()
}

/// Reload one source and all of its placements. A master picture is
/// part of the layout, so it has no independent model element id.
pub fn image_target(row: &Value, path: Option<&str>) -> Option<Value> {
    let mut target =
        if let Some(id) = row["ids"].as_array()?.first() { json!({"id": id}) } else { row["masters"].as_array()?.first()?.clone() };
    if let Some(path) = path {
        target["path"] = json!(path);
    }
    Some(target)
}

impl crate::model::PlacedImage {
    /// Copies of the same linked page can carry different cached revisions.
    /// Keep each copy intact until the user asks to reload the source.
    pub(crate) fn same_image_source(&self, other: &Self) -> bool {
        self.page == other.page && self.path == other.path && (self.path.is_some() || self.picture == other.picture)
    }
}

/// Group placements on plans, sheets and master layouts by file and page, or by embedded picture.
fn images(m: &Model, project: Option<&Path>, pdf: bool) -> Vec<Value> {
    #[derive(Default)]
    struct Placements {
        ids: Vec<Id>,
        masters: Vec<Value>,
    }
    let mut files: Vec<(&crate::model::PlacedImage, Placements)> = Vec::new();
    let placed = m.elements.iter().filter_map(|(id, e)| match e {
        Element::Image(im) => Some((im, Some(*id), None)),
        _ => None,
    });
    let master_pictures = m.browser.masters.iter().flat_map(|(name, layout)| {
        layout.settings.pictures.iter().enumerate().map(move |(i, im)| (im, None, Some(json!({"master":name, "slot":i+1}))))
    });
    for (im, id, master) in placed.chain(master_pictures) {
        if im.page.is_some() != pdf {
            continue;
        }
        let index = files.iter().position(|(first, _)| first.same_image_source(im)).unwrap_or_else(|| {
            files.push((im, Placements::default()));
            files.len() - 1
        });
        files[index].1.ids.extend(id);
        files[index].1.masters.extend(master);
    }
    files
        .into_iter()
        .map(|(im, Placements { ids, masters })| {
            let (picture, path) = (&im.picture, &im.path);
            let label = m.images.get(picture).map_or_else(|| picture.clone(), |p| p.name().to_string());
            let mut row = json!({"name": label, "picture": picture, "instances": ids.len() + masters.len(),
                "ids": ids, "masters": masters, "path": null});
            let status = match path {
                None => "imported",
                Some(path) if located(&mut row, project, path).is_file() => "loaded",
                Some(_) => "not found",
            };
            if let Some(path) = path {
                row["name"] = json!(path.rsplit(['/', '\\']).next().unwrap_or(path));
            }
            row["status"] = json!(status);
            row
        })
        .collect()
}

/// The elements `places` says yes to, in id order.
fn placing(m: &Model, places: impl Fn(&Element) -> bool) -> Vec<Id> {
    m.elements.iter().filter(|(_, e)| places(e)).map(|(id, _)| *id).collect()
}
