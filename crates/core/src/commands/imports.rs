//! What comes from other programs: scans, CAD drawings, meshes, pictures and PDF pages.

use super::*;

/// The scan `point_cloud` reads from `paths`, each of its `formats`, with `options`: its files read a piece at a time, held to
/// the memory the machine has free for the `cap` points the project leaves, and several stations merged at `spacing`. The outer
/// error is a file's; the inner, the scan's.
pub(super) fn read_scan(
    s: &Session,
    c: &str,
    paths: &[PathBuf],
    formats: Vec<cloud::Format>,
    options: &cloud::Options,
    cap: usize,
    spacing: f64,
) -> Result<Result<Cloud, String>, String> {
    // A file is read a piece at a time, so what it takes is the points kept: held to what the machine has free.
    let budget = match memory::Budget::start(cap as u64, cloud::KEPT_BYTES) {
        Ok(b) => b.unwrap_or_else(memory::Budget::none),
        Err(e) => return Err(bad(c, e)),
    }
    .watched(s.progress.clone());
    let mut scans = Vec::with_capacity(paths.len());
    for (path, format) in paths.iter().zip(formats) {
        let len = std::fs::metadata(path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
        if len > cloud::MAX_BYTES {
            return Err(bad(c, format!("{} is too large ({len} bytes; up to {})", path.display(), cloud::MAX_BYTES)));
        }
        // Not buffered here: each reader buffers what it reads in a row, and LAS steps over what it doesn't keep.
        let mut file = std::fs::File::open(path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        let read = cloud::read_from(&mut file, format, options, Some(&budget)).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        let source = path.file_name().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        scans.push((source, read));
    }
    Ok(match <[_; 1]>::try_from(scans) {
        Ok([(source, read)]) => Cloud::new(&source, read),
        Err(scans) => cloud::merge(scans, spacing).and_then(|(read, stations)| Cloud::of_stations(read, stations)),
    })
}

/// A scan brought in from a file, or one the project holds, placed: its middle on `at` and its foot on the level, or where the
/// file's coordinates put it.
pub(super) fn point_cloud(s: &mut Session, p: &Value) -> R {
    let c = "point_cloud";
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let paths: Option<Vec<PathBuf>> = match p.get("path") {
        None | Some(Value::Null) => None,
        Some(Value::String(one)) => Some(vec![PathBuf::from(one)]),
        Some(Value::Array(all)) if all.is_empty() => {
            return Err(bad(c, "`path` is a scan file, or a list of the files of one scan's stations, not an empty list"));
        }
        Some(Value::Array(all)) if all.len() > cloud::MAX_STATIONS => {
            return Err(bad(c, format!("a scan comes from up to {} files, not {}", cloud::MAX_STATIONS, all.len())));
        }
        Some(Value::Array(all)) => Some(
            all.iter()
                .map(|v| v.as_str().map(PathBuf::from).ok_or_else(|| bad(c, format!("`path` lists files by their paths, not {v}"))))
                .collect::<Result<_, _>>()?,
        ),
        Some(v) => return Err(bad(c, format!("`path` is a scan file, or a list of the files of one scan's stations, not {v}"))),
    };
    let (name, scan, new) = match (paths, string(c, p, "cloud")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `path`, a scan file to bring in, or `cloud`, a scan the project holds; not both")),
        (None, None) => {
            return Err(bad(
                c,
                "give `path`, a scan file (PTS, XYZ, PLY, LAS, LAZ or E57) to bring in, or `cloud`, the name of a scan the project holds",
            ));
        }
        (None, Some(n)) => {
            let scan = m.clouds.get(&n).cloned().ok_or_else(|| {
                let names: Vec<&str> = m.clouds.keys().map(String::as_str).collect();
                bad(
                    c,
                    format!(
                        "the project holds no scan named `{n}` (it holds: {})",
                        if names.is_empty() { "none".into() } else { names.join(", ") }
                    ),
                )
            })?;
            (n, scan, false)
        }
        (Some(mut paths), None) => {
            // Keep the verified scan copies until the cloud reader has consumed every path.
            let mut sources = crate::central::folder::files::ImportSources::default();
            if s.central_root.is_some() {
                for path in &mut paths {
                    *path = sources.source(s, &path.to_string_lossy())?;
                }
            }
            let mut formats = Vec::with_capacity(paths.len());
            for path in &paths {
                let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                formats.push(cloud::Format::from_extension(&ext).map_err(|e| bad(c, format!("{}: {e}", path.display())))?);
            }
            let stem = paths
                .first()
                .and_then(|p| p.file_stem())
                .map_or_else(|| "scan".into(), |s| s.to_string_lossy().chars().take(MAX_TEXT).collect());
            let name = string(c, p, "name")?.unwrap_or(stem);
            if name.trim().is_empty() {
                return Err(bad(c, "a scan needs a `name`"));
            }
            if m.clouds.contains_key(&name) {
                return Err(bad(
                    c,
                    format!(
                        "the project already holds a scan named `{name}`: place it again with `cloud`, or bring this file in under another `name`"
                    ),
                ));
            }
            if m.clouds.len() >= cloud::MAX_CLOUDS {
                return Err(bad(c, format!("the project holds {} scans already; delete the point clouds of one first", cloud::MAX_CLOUDS)));
            }
            let scale = match string(c, p, "units")? {
                None => 1000.0,
                Some(u) => cloud::unit(&u).ok_or_else(|| bad(c, format!("`units` is one of mm, cm, m, in, ft, not {u}")))?,
            };
            let spacing = num(c, p, "spacing")?.unwrap_or(0.0);
            // What the project's other scans leave of what it may hold, shared among the files.
            let held: usize = m.clouds.values().map(Cloud::len).sum();
            let cap = cloud::MAX_CLOUD_POINTS.saturating_sub(held);
            if cap == 0 {
                return Err(bad(c, format!("the project's scans hold {held} points, all it may; delete the point clouds of one first")));
            }
            let options = cloud::Options { scale, spacing, cap: (cap / paths.len()).max(1) };
            // A COPC file is an index already: it's read as it is, its top in the project, unless `index` is false.
            let copc = paths.len() == 1
                && formats.first() == Some(&cloud::Format::Laz)
                && p.get("index") != Some(&Value::Bool(false))
                && is_copc(&paths[0]);
            let index = if copc { paths.first().cloned() } else { index_at(s, c, p, &paths, &name)? };
            let key = cloud::ScanKey { paths: paths.clone(), index: index.clone(), scale, spacing, cap };
            // A scan read ahead for these files and options is what reading them would give (`Session::read_scan_ahead`).
            let ahead = s.scan_read.take().filter(|r| r.key == key).map(|r| r.cloud);
            let scan = match (ahead, &index) {
                (Some(cloud), _) => Ok(cloud),
                (None, Some(at)) if copc => link_copc(s, c, at, scale, cap)?,
                (None, Some(out)) => index_scan(s, c, &paths, formats, scale, out, cap)?,
                (None, None) => read_scan(s, c, &paths, formats, &options, cap, spacing)?,
            };
            if s.keep_scan
                && let Ok(cloud) = &scan
            {
                s.scan_read = Some(cloud::ScanRead { key, cloud: cloud.clone() });
            }
            (name, scan.map_err(|e| bad(c, e))?, true)
        }
    };
    let (lo, _) = scan.bounds();
    let origin = scan.origin();
    let mut site = m.site().clone();
    let mut acquired = None;
    let mut angle = 0.0;
    let (mut at, mut offset) = match string(c, p, "origin")?.as_deref() {
        None | Some("centre" | "center") => (P2(0.0, 0.0), -lo[2]),
        Some("shared") => {
            // Its file's coordinates are the map's: its middle goes where the active location puts it, turned to match.
            if flag(c, p, "acquire")? {
                site.acquire([origin[0], origin[1], origin[2] + lo[2]]);
                site.check().map_err(|e| bad(c, e))?;
                acquired = Some(site.location(m.coordinates.survey));
            }
            let here = site.to_internal(origin);
            if !here.iter().all(|x| x.abs() <= MAX_COORD) {
                return Err(bad(c, far_message(here)));
            }
            angle = -site.rotation;
            (P2(here[0], here[1]), here[2] - m.elevation(level))
        }
        Some("file") => {
            let z = origin[2] - m.elevation(level);
            if !(origin[0].abs() <= MAX_COORD && origin[1].abs() <= MAX_COORD && z.abs() <= MAX_COORD) {
                return Err(bad(
                    c,
                    format!(
                        "the scan's middle lies at {origin:?} mm in its file, past the {MAX_COORD} mm a model reaches: place it by its `centre`"
                    ),
                ));
            }
            (P2(origin[0], origin[1]), z)
        }
        Some(o) => {
            return Err(bad(
                c,
                format!(
                    "`origin` is centre (its middle on `at`, its foot on the level), file (where its file puts it) or shared (where \
                     its coordinates, the map's, put it by the active location), not {o}"
                ),
            ));
        }
    };
    if let Some(a) = point_opt(c, p, "at")? {
        at = a;
    }
    if let Some(o) = num(c, p, "offset")? {
        offset = o;
    }
    if let Some(a) = num(c, p, "angle")? {
        angle = a;
    }
    let (points, read) = (scan.len(), scan.read());
    let index = scan.index().map(|r| json!({"path": r.path, "count": r.count, "bytes": scan.indexed().map(|i| i.source().size())}));
    let m = s.model_mut();
    if new {
        m.clouds.insert(name.clone(), scan);
    }
    if acquired.is_some() {
        m.set_site(site);
    }
    let id = m.insert(Element::PointCloud(PointCloud { cloud: name.clone(), level, at, offset, angle, transparency: 0, visible: true }));
    Ok(json!({"id": id, "cloud": name, "points": points, "read": read, "origin": origin, "acquired": acquired, "index": index}))
}

/// Files of more than this many bytes are indexed when `point_cloud`'s `index` is `auto`: a few million points, past which a
/// project's share of them is a thin one.
pub(super) const INDEX_BYTES: u64 = 64 << 20;

/// Where `point_cloud` builds the index of scan `name` from `paths`, as its `index` says, if it does: in a folder beside the
/// project named for it, `house_clouds/` beside `house.arch`; beside the scan's first file while the project has none.
pub(super) fn index_at(s: &Session, c: &str, p: &Value, paths: &[PathBuf], name: &str) -> Result<Option<PathBuf>, String> {
    let wanted = match p.get("index") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::String(a)) if a == "auto" => None,
        Some(v) => return Err(bad(c, format!("`index` is true, false or \"auto\", not {v}"))),
    };
    let big = || paths.iter().map(|p| std::fs::metadata(p).map_or(0, |m| m.len())).sum::<u64>() > INDEX_BYTES;
    if !wanted.unwrap_or_else(big) {
        return Ok(None);
    }
    // A session that may only read writes no index.
    if s.read_only.is_some() {
        return match wanted {
            Some(true) => Err(bad(c, "this session may only read, so it builds no index: give `index: false`")),
            _ => Ok(None),
        };
    }
    let cache = match string(c, p, "index_dir")? {
        Some(d) => Some(PathBuf::from(d)),
        None => s.index_dir.clone(),
    };
    Ok(Some(index_home(s, name, cache.as_deref(), paths.first().and_then(|p| p.parent()))))
}

/// Where this project keeps the index of scan `name`: in the folder of indexes `cache` (the user's), named for the project and
/// the scan; else in its folder of them beside it (`house_clouds/` beside `house.arch`), or, while it has no file, in `scan_dir`,
/// beside the scan's first file.
pub(crate) fn index_home(s: &Session, name: &str, cache: Option<&std::path::Path>, scan_dir: Option<&std::path::Path>) -> PathBuf {
    let file: String = name.chars().map(|ch| if ch.is_alphanumeric() || " -_.()".contains(ch) { ch } else { '_' }).collect();
    let stem = s.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned());
    if let Some(dir) = cache {
        let named = stem.map_or_else(|| file.trim().to_string(), |stem| format!("{stem}_{}", file.trim()));
        return dir.join(format!("{named}.oaspc"));
    }
    let dir = match &s.path {
        Some(project) => clouds_folder(project),
        None => scan_dir.map_or_else(PathBuf::new, std::path::Path::to_path_buf),
    };
    dir.join(format!("{}.oaspc", file.trim()))
}

/// The folder of indexes beside the project at `project`: `house_clouds/` beside `house.arch`.
pub(super) fn clouds_folder(project: &std::path::Path) -> PathBuf {
    let stem = project.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    project.parent().map_or_else(|| PathBuf::from(format!("{stem}_clouds")), |d| d.join(format!("{stem}_clouds")))
}

/// Whether `at` is named as an index. An index's paths come from the project's file, which is hostile: only a `.oaspc` file is
/// ever deleted, written over, moved or copied.
pub(super) fn is_index_file(at: &std::path::Path) -> bool {
    at.extension().is_some_and(|e| e.eq_ignore_ascii_case("oaspc"))
}

/// Whether two paths name one file or folder: the same, or the same once the system resolved them (a case or a link apart).
pub(super) fn same_place(a: &std::path::Path, b: &std::path::Path) -> bool {
    a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether the index at `at` is another project's: in a folder of indexes (`<name>_clouds/`) that isn't this project's, as one
/// is after Save As saved the project that built it under another name.
pub(crate) fn in_another_project(s: &Session, at: &std::path::Path) -> bool {
    let (Some(project), Some(dir)) = (&s.path, at.parent()) else { return false };
    dir.file_name().is_some_and(|n| n.to_string_lossy().ends_with("_clouds")) && !same_place(dir, &clouds_folder(project))
}

/// The scan `point_cloud` brings in from `paths` with every point of it in an index at `out`, and the top of the index, no
/// more than `cap` points, in the project. The outer error is a file's; the inner, the scan's.
pub(super) fn index_scan(
    s: &Session,
    c: &str,
    paths: &[PathBuf],
    formats: Vec<cloud::Format>,
    scale: f64,
    out: &std::path::Path,
    cap: usize,
) -> Result<Result<Cloud, String>, String> {
    let budget = match memory::Budget::start(cap as u64, cloud::KEPT_BYTES) {
        Ok(b) => b.unwrap_or_else(memory::Budget::none),
        Err(e) => return Err(bad(c, e)),
    }
    .watched(s.progress.clone());
    let mut files = Vec::with_capacity(paths.len());
    for (path, format) in paths.iter().zip(formats) {
        let file = std::fs::File::open(path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
        let name = path.file_name().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        files.push(cloud::index::Input { name, src: Box::new(file), format });
    }
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| bad(c, format!("the folder {} can't be made: {e}", dir.display())))?;
    }
    let built = cloud::index::build(files, scale, out, cap, Some(&budget), s.progress.clone()).map_err(|e| bad(c, e))?;
    let r = cloud::lod::IndexRef {
        path: cloud::lod::relative(out, s.path.as_deref()),
        full: Some(out.to_string_lossy().into_owned()),
        id: cloud::lod::IndexRef::id_of(built.id),
        count: built.count,
        levels: built.levels,
        sources: paths.iter().map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone()).to_string_lossy().into_owned()).collect(),
        scale: Some(scale),
        kind: None,
    };
    let scan = match <[_; 1]>::try_from(built.stations) {
        Ok([one]) => Cloud::new(&one.source, built.scan),
        Err(stations) => Cloud::of_stations(built.scan, stations),
    };
    Ok(scan.and_then(|cloud| cloud.with_index(r)).and_then(|cloud| {
        cloud.attach(s.path.as_deref())?;
        Ok(cloud)
    }))
}

/// Whether the file at `path` is COPC: LAZ whose points are written node by node, with its hierarchy.
pub(super) fn is_copc(path: &std::path::Path) -> bool {
    #[cfg(feature = "laz")]
    return std::fs::File::open(path).is_ok_and(|mut f| cloud::copc::is_copc(&mut f));
    #[cfg(not(feature = "laz"))]
    {
        let _ = path;
        false
    }
}

/// The COPC file at `path` (`scale` mm to its unit) as a scan whose index it is: its levels from the root that fit in `cap`
/// points in the project, the rest read from it as views zoom in, nothing built. The outer error is the file's; the inner,
/// the scan's.
#[cfg(feature = "laz")]
pub(super) fn link_copc(s: &Session, c: &str, path: &std::path::Path, scale: f64, cap: usize) -> Result<Result<Cloud, String>, String> {
    use cloud::source::NodeSource;
    let copc = cloud::copc::Copc::open(path, scale).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    let (scan, levels) = match cloud::copc::top(&copc, cap) {
        Ok(top) => top,
        Err(e) => return Ok(Err(e)),
    };
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let r = cloud::lod::IndexRef {
        path: cloud::lod::relative(&full, s.path.as_deref()),
        full: Some(full.to_string_lossy().into_owned()),
        id: cloud::lod::IndexRef::id_of(copc.id()),
        count: copc.count(),
        levels,
        sources: vec![full.to_string_lossy().into_owned()],
        scale: Some(scale),
        kind: Some("copc".into()),
    };
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Ok(Cloud::new(&name, scan).and_then(|cloud| cloud.with_index(r)).and_then(|cloud| {
        cloud.attach(s.path.as_deref())?;
        Ok(cloud)
    }))
}

#[cfg(not(feature = "laz"))]
pub(super) fn link_copc(_: &Session, c: &str, _: &std::path::Path, _: f64, _: usize) -> Result<Result<Cloud, String>, String> {
    Err(bad(c, "this build reads no LAZ, so no COPC"))
}

/// A scan's index: found again (at `path`, or where the project holds it), said of, built again from its files, or deleted;
/// or the project's indexes no scan names, deleted.
pub(super) fn point_cloud_index(s: &mut Session, p: &Value) -> R {
    let c = "point_cloud_index";
    let action = string(c, p, "action")?.unwrap_or_else(|| "find".into());
    if action == "purge" {
        return purge_indexes(s, c);
    }
    let name = string(c, p, "cloud")?.ok_or_else(|| bad(c, "give `cloud`, the name of a scan the project holds"))?;
    let scan = s.model.clouds.get(&name).cloned().ok_or_else(|| bad(c, format!("the project holds no scan named `{name}`")))?;
    let r = scan.index().cloned().ok_or_else(|| bad(c, format!("scan `{name}` has no index: the project holds all its points")))?;
    let found = || cloud::lod::places(&r, s.path.as_deref(), s.index_dir.as_deref()).into_iter().find(|at| at.is_file());
    // Built, moved or copied ahead, on a thread of its own, from the same files: taken as it is.
    if matches!(action.as_str(), "rebuild" | "move" | "copy")
        && let Some(built) = s.index_built.take().filter(|b| b.name == name && b.cloud.index().is_some_and(|b| b.sources == r.sources))
    {
        s.model_mut().clouds.insert(name.clone(), built.cloud);
        return Ok(built.reply);
    }
    match action.as_str() {
        "find" => {}
        "info" => {
            let at = scan.indexed().map(|i| i.path().to_path_buf()).or_else(found);
            let bytes = at.as_ref().and_then(|at| std::fs::metadata(at).ok()).map(|m| m.len());
            return Ok(json!({
                "cloud": name, "path": r.path, "found": at.map(|at| at.to_string_lossy().into_owned()), "bytes": bytes,
                "count": r.count, "levels": r.levels, "open": scan.indexed().is_some(), "sources": r.sources,
            }));
        }
        "delete" => {
            if s.read_only.is_some() {
                return Err(bad(c, "this session may only read, so it deletes no index"));
            }
            // An index open stays readable to whoever holds it (the file is deleted when the last one lets go of it). A COPC
            // file isn't the project's to delete: it's only let go.
            let at = scan.indexed().map(|i| i.path().to_path_buf()).or_else(found);
            let at = at.filter(|at| cloud::lod::Indexed::is_ours(&r) && is_index_file(at));
            if let Some(at) = &at {
                std::fs::remove_file(at).map_err(|e| bad(c, format!("{} can't be deleted: {e}", at.display())))?;
            }
            s.model_mut().clouds.insert(name.clone(), scan.without_index());
            return Ok(json!({"cloud": name, "deleted": at.map(|at| at.to_string_lossy().into_owned())}));
        }
        "rebuild" => {
            if !cloud::lod::Indexed::is_ours(&r) {
                return Err(bad(c, format!("scan `{name}`'s index is a COPC file, read as it is: there's nothing to build")));
            }
            if r.sources.is_empty() {
                return Err(bad(c, format!("scan `{name}`'s index doesn't say what files it was built from: bring them in again")));
            }
            let paths: Vec<PathBuf> = r.sources.iter().map(PathBuf::from).collect();
            let mut formats = Vec::with_capacity(paths.len());
            for path in &paths {
                let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                formats.push(cloud::Format::from_extension(&ext).map_err(|e| bad(c, format!("{}: {e}", path.display())))?);
            }
            // Another project's (this one saved from it under another name) is left to it, and this one's built beside it.
            let at = found().unwrap_or_else(|| cloud::lod::resolve(&r.path, s.path.as_deref()));
            let left = in_another_project(s, &at).then_some(at.clone());
            let out = if left.is_some() { index_home(s, &name, s.index_dir.as_deref(), None) } else { at };
            if !is_index_file(&out) {
                return Err(bad(c, format!("scan `{name}`'s index is at {}, which isn't a `.oaspc` file", out.display())));
            }
            let held: usize = s.model.clouds.iter().filter(|(n, _)| **n != name).map(|(_, c)| c.len()).sum();
            let cap = cloud::MAX_CLOUD_POINTS.saturating_sub(held).max(1);
            let scale = r.scale.unwrap_or(1000.0);
            let built = index_scan(s, c, &paths, formats, scale, &out, cap)?.map_err(|e| bad(c, e))?;
            let count = built.index().map_or(0, |r| r.count);
            s.model_mut().clouds.insert(name.clone(), built);
            let mut reply = json!({"cloud": name, "path": out.to_string_lossy(), "count": count});
            if let Some(left) = left {
                reply["left"] = json!(left.to_string_lossy());
            }
            return Ok(reply);
        }
        "move" | "copy" => return relocate_index(s, c, p, &name, &scan, &r, action == "copy"),
        a => return Err(bad(c, format!("`action` is find, info, rebuild, move, copy, delete or purge, not {a}"))),
    }
    let Some(path) = string(c, p, "path")? else {
        scan.attach_in(s.path.as_deref(), s.index_dir.as_deref()).map_err(|e| bad(c, e))?;
        return Ok(json!({"cloud": name, "path": r.path}));
    };
    let at = beside(s, &path);
    let r = cloud::lod::IndexRef { path: cloud::lod::relative(&at, s.path.as_deref()), full: Some(at.to_string_lossy().into_owned()), ..r };
    let moved = scan.with_index(r.clone()).map_err(|e| bad(c, e))?;
    moved.attach(s.path.as_deref()).map_err(|e| bad(c, e))?;
    s.model_mut().clouds.insert(name.clone(), moved);
    Ok(json!({"cloud": name, "path": r.path}))
}

/// `point_cloud_index`'s `move` and `copy`: scan `name`'s index (`r`, held by `scan`) moved, or copied, to `to` (beside the
/// project, a relative one), or to where this project keeps it, and the scan holding it there. A file already there isn't
/// overwritten.
pub(super) fn relocate_index(s: &mut Session, c: &str, p: &Value, name: &str, scan: &Cloud, r: &cloud::lod::IndexRef, copy: bool) -> R {
    let verb = if copy { "copies" } else { "moves" };
    if s.read_only.is_some() {
        return Err(bad(c, format!("this session may only read, so it {verb} no index")));
    }
    if !cloud::lod::Indexed::is_ours(r) {
        return Err(bad(c, format!("scan `{name}`'s index is a COPC file, read where it is: it's never moved or copied")));
    }
    let from = scan
        .indexed()
        .map(|i| i.path().to_path_buf())
        .or_else(|| cloud::lod::places(r, s.path.as_deref(), s.index_dir.as_deref()).into_iter().find(|at| at.is_file()))
        .ok_or_else(|| bad(c, format!("scan `{name}`'s index can't be found: find it first (`path`)")))?;
    let to = match string(c, p, "to")? {
        Some(to) => beside(s, &to),
        None if s.path.is_none() => return Err(bad(c, "the project has no file, so nowhere beside it: save it first, or give `to`")),
        None => index_home(s, name, s.index_dir.as_deref(), None),
    };
    if let Some(other) = [&from, &to].into_iter().find(|at| !is_index_file(at)) {
        return Err(bad(c, format!("{} isn't a `.oaspc` file", other.display())));
    }
    if same_place(&from, &to) {
        return Err(bad(c, format!("scan `{name}`'s index is already at {}", to.display())));
    }
    if to.exists() {
        return Err(bad(c, format!("there's already a file at {}: delete it, or give `to` another place", to.display())));
    }
    let deleted = cloud::lod::relocate(&from, &to, copy, s.progress.as_deref()).map_err(|e| bad(c, e))?;
    let r = cloud::lod::IndexRef {
        path: cloud::lod::relative(&to, s.path.as_deref()),
        full: Some(to.to_string_lossy().into_owned()),
        ..r.clone()
    };
    let moved = scan.clone().with_index(r.clone()).map_err(|e| bad(c, e))?;
    moved.attach(s.path.as_deref()).map_err(|e| bad(c, e))?;
    s.model_mut().clouds.insert(name.to_string(), moved);
    let mut reply = json!({"cloud": name, "path": r.path, "from": from.to_string_lossy()});
    if !copy && !deleted {
        reply["left"] = json!(from.to_string_lossy());
    }
    Ok(reply)
}

/// The indexes in the project's folder of them (`<project>_clouds/`) and in the user's (`index_dir`) that no scan of the
/// project names, deleted: what a scan deleted, or undone, left behind.
pub(super) fn purge_indexes(s: &mut Session, c: &str) -> R {
    if s.read_only.is_some() {
        return Err(bad(c, "this session may only read, so it deletes no index"));
    }
    let project = s.path.clone().ok_or_else(|| bad(c, "the project has no file, so no folder of indexes to purge: save it first"))?;
    let stem = project.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let named: std::collections::BTreeSet<PathBuf> = s
        .model
        .clouds
        .values()
        .filter_map(Cloud::index)
        .flat_map(|r| cloud::lod::places(r, s.path.as_deref(), s.index_dir.as_deref()))
        .filter_map(|p| std::fs::canonicalize(p).ok())
        .collect();
    let mut dirs = Vec::new();
    dirs.extend(project.parent().map(|d| (d.join(format!("{stem}_clouds")), String::new())));
    dirs.extend(s.index_dir.clone().map(|d| (d, format!("{stem}_"))));
    let mut deleted = Vec::new();
    for (dir, prefix) in dirs {
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        for f in files.flatten() {
            let path = f.path();
            let ours = path.extension().is_some_and(|e| e == "oaspc")
                && path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&prefix));
            let canon = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if ours && !named.contains(&canon) && std::fs::remove_file(&path).is_ok() {
                deleted.push(path.to_string_lossy().into_owned());
            }
        }
    }
    Ok(json!({"deleted": deleted}))
}

/// Every scan's index opened; the scans whose index couldn't be, as `{cloud, error}`: a view draws the top of them the project
/// holds.
pub(super) fn reindex(s: &Session) -> Vec<Value> {
    s.model
        .clouds
        .iter()
        .filter_map(|(name, scan)| {
            scan.attach_in(s.path.as_deref(), s.index_dir.as_deref()).err().map(|error| json!({"cloud": name, "error": error}))
        })
        .collect()
}

/// The file `path` names, a relative one beside the project's file: where a link or a linked drawing is read from.
pub(super) fn beside(s: &Session, path: &str) -> PathBuf {
    let at = PathBuf::from(path);
    match (&s.path, at.is_relative()) {
        (Some(project), true) => project.parent().map_or(at.clone(), |dir| dir.join(&at)),
        _ => at,
    }
}

/// The bytes of the DXF file `path` (a DWG's, read by the session's DWG reader, as the DXF it becomes) and notes on what a
/// DWG's read left out, or why it can't be brought in.
pub(super) fn read_dxf_file(s: &Session, path: &str) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut sources = crate::central::folder::files::ImportSources::default();
    let full = if s.central_root.is_some() { sources.source(s, path)? } else { beside(s, path) };
    match ext(&full).as_str() {
        "dxf" => {}
        "dwg" => {
            let Some(read) = &s.dwg else {
                return Err(format!(
                    "{}: this OpenArchiStudio has no DWG reader built in; save it as DXF (any version, ASCII) from the program that \
                     made it, or convert it with a DWG to DXF converter, and bring that in",
                    full.display()
                ));
            };
            return read(&full).map_err(|e| format!("{}: {e}", full.display()));
        }
        other => return Err(format!("{}: a .{other} file isn't a CAD drawing OpenArchiStudio reads; it reads DXF", full.display())),
    }
    let len = std::fs::metadata(&full).map_err(|e| format!("{}: {e}", full.display()))?.len();
    if len > crate::dxf::MAX_BYTES as u64 {
        return Err(format!("{} is too large ({len} bytes; up to {})", full.display(), crate::dxf::MAX_BYTES));
    }
    std::fs::read(&full).map(|bytes| (bytes, Vec::new())).map_err(|e| format!("{}: {e}", full.display()))
}

/// The CAD import `id` names, by id or GUID.
pub(super) fn cad_import<'m>(c: &str, m: &'m Model, p: &Value) -> Result<(Id, &'m CadImport), String> {
    let v = p.get("id").filter(|v| !v.is_null()).ok_or_else(|| bad(c, "`id`, a CAD import's id or GUID, is required"))?;
    let id = element_id(c, m, v)?;
    match m.elements.get(id) {
        Some(Element::CadImport(ci)) => Ok((id, ci)),
        Some(e) => Err(bad(c, format!("{} {id} isn't a CAD import", e.category()))),
        None => Err(bad(c, format!("no element {id}"))),
    }
}

/// `key`, a list of a drawing's layer names, each one it has.
pub(super) fn layer_list(c: &str, p: &Value, key: &str, cad: &Cad) -> Result<Vec<String>, String> {
    match p.get(key) {
        v if absent(v) => Ok(Vec::new()),
        Some(Value::Array(a)) if a.len() <= crate::model::MAX_HIDDEN => a
            .iter()
            .map(|v| {
                let n = v.as_str().ok_or_else(|| bad(c, format!("`{key}` lists layers by name, not {v}")))?;
                if cad.dxf().layer(n).is_none() {
                    let names: Vec<&str> = cad.dxf().layers.iter().take(20).map(|l| l.name.as_str()).collect();
                    let more = if cad.dxf().layers.len() > 20 { "…" } else { "" };
                    return Err(bad(c, format!("the drawing has no layer `{n}` (it has: {}{more})", names.join(", "))));
                }
                Ok(n.to_string())
            })
            .collect(),
        Some(v) => Err(bad(c, format!("`{key}` is a list of layer names, of up to {}, not {v}", crate::model::MAX_HIDDEN))),
        None => Ok(Vec::new()),
    }
}

/// A drawing's layers as a reply lists them: each with its colour, its linetype, and whether it shows.
pub(super) fn layers_json(cad: &Cad, hidden: &BTreeSet<String>, in_view: Option<&BTreeSet<String>>) -> Value {
    let rows: Vec<Value> = cad
        .dxf()
        .layers
        .iter()
        .map(|l| {
            let color = l.color.rgb().map(|c| json!([c.0, c.1, c.2]));
            let mut row = json!({"name": l.name, "color": color, "linetype": l.linetype, "shown": !hidden.contains(&l.name)});
            if let Some(v) = in_view {
                row["shown_in_view"] = json!(!hidden.contains(&l.name) && !v.contains(&l.name));
            }
            row
        })
        .collect();
    json!(rows)
}

/// The layers a drawing's file has off or frozen: those an import of only its visible layers hides.
pub(super) fn off_layers(cad: &Cad) -> BTreeSet<String> {
    cad.dxf().layers.iter().filter(|l| l.off || l.frozen).map(|l| l.name.clone()).collect()
}

/// A DXF drawing brought in, or one the project holds placed again, as an element: Revit's Import CAD (and Link CAD).
/// The 3D model at `path` read as `import_mesh` reads it, an OBJ in `units` with `up` its file's up axis.
pub(super) fn read_mesh(s: &Session, c: &str, path: &Path, units: Option<&str>, up: Option<&str>) -> Result<crate::mesh_in::Read, String> {
    let format = ext(path);
    let beside = |name: &str| -> Option<Vec<u8>> {
        // Only a file beside it or under it: a name that climbs out (`..`) or is absolute is not read.
        let rel = Path::new(name);
        let ok = rel.components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir));
        let dir = path.parent()?;
        if !ok || s.central_root.is_some() {
            return None;
        }
        let f = dir.join(rel);
        (std::fs::metadata(&f).ok()?.len() <= crate::mesh_in::MAX_BYTES as u64).then(|| std::fs::read(f).ok()).flatten()
    };
    let size = std::fs::metadata(path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?.len();
    if size > crate::mesh_in::MAX_BYTES as u64 {
        return Err(bad(c, format!("{} is larger than {} MB", path.display(), crate::mesh_in::MAX_BYTES >> 20)));
    }
    let bytes = std::fs::read(path).map_err(|e| bad(c, format!("{}: {e}", path.display())))?;
    match format.as_str() {
        "obj" => {
            let mm = match units {
                None => 1000.0,
                Some(u) => crate::cloud::unit(u).ok_or_else(|| bad(c, format!("`units` is one of mm, cm, m, in, ft, not {u}")))?,
            };
            let up_is_y = match up {
                None | Some("y") => true,
                Some("z") => false,
                Some(other) => return Err(bad(c, format!("`up` is y or z, not {other}"))),
            };
            let text = String::from_utf8_lossy(&bytes);
            if s.central_root.is_some() && text.lines().any(|line| line.split_whitespace().next() == Some("mtllib")) {
                return Err(bad(c, crate::mesh_in::EXTERNAL_MESH));
            }
            crate::mesh_in::obj(&text, mm, up_is_y, |lib| beside(lib).map(|b| String::from_utf8_lossy(&b).into_owned()))
        }
        "gltf" | "glb" => {
            if units.is_some() || up.is_some() {
                return Err(bad(c, "a glTF is in metres with y up, as its specification says: give no `units` or `up`"));
            }
            if s.central_root.is_some() { crate::mesh_in::embedded_gltf(&bytes) } else { crate::mesh_in::gltf(&bytes, beside) }
        }
        other => return Err(bad(c, format!("bring in an .obj, .gltf or .glb, not `.{other}`"))),
    }
    .map_err(|e| bad(c, format!("{}: {e}", path.display())))
}

/// Where object `o` of a 3D model stands: the middle of its base, mm, rounded to a thousandth.
pub(super) fn mesh_origin(o: &crate::mesh_in::Object) -> [f64; 3] {
    let pts = o.parts.iter().flat_map(|p| p.tris.iter().flatten());
    let (lo, hi) = pts.fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), q| {
        ([lo[0].min(q[0]), lo[1].min(q[1]), lo[2].min(q[2])], [hi[0].max(q[0]), hi[1].max(q[1]), hi[2].max(q[2])])
    });
    [((lo[0] + hi[0]) / 2.0 * 1e3).round() / 1e3, ((lo[1] + hi[1]) / 2.0 * 1e3).round() / 1e3, (lo[2] * 1e3).round() / 1e3]
}

/// The forms of object `o` about `origin`, a form for each of its materials; the colours the file gives them in `colours`.
pub(super) fn mesh_forms(
    o: &crate::mesh_in::Object,
    origin: [f64; 3],
    colours: &mut BTreeMap<String, [u8; 4]>,
) -> Vec<crate::object::Form> {
    o.parts
        .iter()
        .map(|part| {
            let material = if part.material.name == "Default" { String::new() } else { part.material.name.clone() };
            if let (false, Some(rgba)) = (material.is_empty(), part.material.rgba) {
                colours.entry(material.clone()).or_insert(rgba);
            }
            let local = |q: &[f64; 3]| [q[0] - origin[0], q[1] - origin[1], q[2] - origin[2]].map(|v| (v * 1e3).round() / 1e3 + 0.0);
            let mesh: Vec<[[f64; 3]; 3]> = part.tris.iter().map(|t| [local(&t[0]), local(&t[1]), local(&t[2])]).collect();
            crate::object::Form { mesh: Arc::new(mesh), material, ..crate::object::Form::default() }
        })
        .collect()
}

/// The materials a 3D model named that the project hadn't (`known`), coloured as the file says.
pub(super) fn mesh_colours(m: &mut Model, known: &std::collections::HashSet<String>, colours: BTreeMap<String, [u8; 4]>) {
    m.adopt_materials();
    for (name, [r, g, b, a]) in colours.into_iter().filter(|(n, _)| !known.contains(n)) {
        if let Some(x) = m.materials.get_mut(&name) {
            x.color = [r, g, b];
            x.transparency = (100 - u16::from(a) * 100 / 255) as u8;
        }
    }
}

pub(super) fn import_mesh(s: &mut Session, p: &Value) -> R {
    use crate::object::{Category, MAX_FORMS, ObjectDefinition};
    let c = "import_mesh";
    let source = string(c, p, "path")?.ok_or_else(|| bad(c, "`path` is required: an .obj, .gltf or .glb file"))?;
    let mut sources = crate::central::folder::files::ImportSources::default();
    let path = sources.source(s, &source)?;
    let level = level_param(c, &s.model, p, "level")?;
    let at = point_opt(c, p, "at")?.unwrap_or(P2(0.0, 0.0));
    let (units, up) =
        if absent(p.get("units")) && absent(p.get("up")) { (None, None) } else { (string(c, p, "units")?, string(c, p, "up")?) };
    let fallback = string(c, p, "name")?.filter(|name| !name.trim().is_empty());
    let read = read_mesh(s, c, &path, units.as_deref(), up.as_deref())?;
    // Where it is kept, so Manage Links finds it whatever folder the project is later opened from.
    let kept = if s.central_root.is_some() {
        source
    } else {
        std::path::absolute(&path).unwrap_or_else(|_| path.clone()).to_string_lossy().into_owned()
    };
    let mut left_out: BTreeMap<String, usize> = read.left_out.clone();
    if read.objects.is_empty() {
        let why = if left_out.is_empty() { String::new() } else { format!(" (left out: {left_out:?})") };
        return Err(bad(c, format!("{} has no triangles to bring in{why}", path.display())));
    }
    let m = Arc::make_mut(&mut s.model);
    let known: std::collections::HashSet<String> = m.materials.keys().cloned().collect();
    let mut colours: BTreeMap<String, [u8; 4]> = BTreeMap::new();
    let (mut objects, mut components) = (Vec::new(), Vec::new());
    for o in read.objects {
        // The object stands on its base, its middle on its origin; the component puts it back where the file has it.
        let origin = mesh_origin(&o);
        if o.parts.len() > MAX_FORMS {
            *left_out.entry(format!("objects of more than {MAX_FORMS} materials")).or_default() += 1;
            continue;
        }
        let forms = mesh_forms(&o, origin, &mut colours);
        // Preserve the object's original key for reload, even when its generated object takes the file's name.
        let stem = if (o.name.trim().is_empty() || read.unnamed.contains(&o.name))
            && let Some(name) = &fallback
        {
            name.clone()
        } else if o.name.trim().is_empty() {
            "Imported".to_string()
        } else {
            o.name.clone()
        };
        let name = (1..=1000)
            .map(|n| if n == 1 { stem.clone() } else { format!("{} ({n})", stem.chars().take(MAX_TEXT - 8).collect::<String>()) })
            .find(|n| !m.objects.contains_key(n))
            .ok_or_else(|| bad(c, format!("the project has too many objects named `{stem}`")))?;
        let source = crate::mesh_in::Source { path: kept.clone(), object: o.name.clone(), origin, units: units.clone(), up: up.clone() };
        let mut object = ObjectDefinition { category: Category::Generic, forms, source: Some(source), ..ObjectDefinition::default() };
        object.types.insert("Imported".into(), BTreeMap::new());
        if let Err(why) = object.check(&|_| true) {
            *left_out.entry(format!("objects whose object can't be made ({why})")).or_default() += 1;
            continue;
        }
        m.objects.insert(name.clone(), object);
        let id = m.insert(Element::Component(Component {
            solid_cuts: Vec::new(),
            tilt: None,
            adaptive: None,
            object: name.clone(),
            type_name: "Imported".into(),
            level,
            at: P2(at.0 + origin[0], at.1 + origin[1]),
            angle: 0.0,
            offset: origin[2],
            mirrored: false,
            params: BTreeMap::new(),
            host: None,
            panel: None,
        }));
        objects.push(name);
        components.push(id);
    }
    if components.is_empty() {
        return Err(bad(c, format!("nothing of {} could come in: {left_out:?}", path.display())));
    }
    mesh_colours(m, &known, colours);
    Ok(json!({"components": components, "objects": objects, "left_out": left_out}))
}

/// Reload a 3D model, as Manage Links does: the file the objects made from it name read again (or, with `from`, another
/// file in its place), each object's forms rebuilt from its object about the point it stood on, so its components stay.
pub(super) fn reload_mesh(s: &mut Session, p: &Value) -> R {
    let c = "reload_mesh";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, the 3D model's file as Manage Links lists it, is required"))?;
    let from = string(c, p, "from")?;
    let of_it: Vec<(String, crate::mesh_in::Source)> = s
        .model
        .objects
        .iter()
        .filter_map(|(n, f)| f.source.as_ref().filter(|src| src.path == path).map(|src| (n.clone(), src.clone())))
        .collect();
    let Some((_, first)) = of_it.first() else {
        return Err(bad(c, format!("no object of the project was made from `{path}`")));
    };
    let read_from = from.clone().unwrap_or_else(|| path.clone());
    let mut sources = crate::central::folder::files::ImportSources::default();
    let read_path = sources.source(s, &read_from)?;
    let read = read_mesh(s, c, &read_path, first.units.as_deref(), first.up.as_deref())?;
    let kept = match &from {
        Some(name) if s.central_root.is_some() => name.clone(),
        Some(_) => std::path::absolute(&read_path).unwrap_or(read_path.clone()).to_string_lossy().into_owned(),
        None => path.clone(),
    };
    let m = s.model_mut();
    let known: std::collections::HashSet<String> = m.materials.keys().cloned().collect();
    let mut colours: BTreeMap<String, [u8; 4]> = BTreeMap::new();
    let (mut reloaded, mut missing) = (Vec::new(), Vec::new());
    for (name, source) in of_it {
        let Some(object) = read.objects.iter().find(|o| o.name == source.object) else {
            missing.push(name);
            continue;
        };
        let forms = mesh_forms(object, source.origin, &mut colours);
        let Some(object) = m.objects.get_mut(&name) else { continue };
        object.forms = forms;
        object.source = Some(crate::mesh_in::Source { path: kept.clone(), ..source });
        reloaded.push(name);
    }
    mesh_colours(m, &known, colours);
    Ok(json!({"path": kept, "reloaded": reloaded, "missing": missing}))
}

/// The picture of the PNG, JPEG or WebP file at `path`, as the project would hold it; of a PDF, a picture of its page `page` (the
/// first unless given), and the page read as a drawing.
pub(super) fn read_picture(
    c: &str,
    s: &Session,
    path: &str,
    page: Option<u32>,
    stem: Option<&str>,
) -> Result<(crate::texture::Picture, Option<crate::pdf_in::PdfDoc>), String> {
    let mut sources = crate::central::folder::files::ImportSources::default();
    let full = if s.central_root.is_some() { sources.source(s, path)? } else { beside(s, path) };
    let pdf = ext(&full) == "pdf";
    let size = std::fs::metadata(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?.len();
    if pdf && size > crate::pdf_in::MAX_BYTES {
        return Err(bad(c, format!("{} is {size} bytes; a PDF to place is up to {}", full.display(), crate::pdf_in::MAX_BYTES)));
    }
    if !pdf && size > texture::MAX_BYTES as u64 {
        crate::memory::Budget::start(size, 1).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    }
    if page.is_some() && !pdf {
        return Err(bad(c, "`page` is a PDF's: give a .pdf, or no `page`"));
    }
    let bytes = std::fs::read(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    let name = match stem.filter(|name| !name.trim().is_empty()) {
        Some(name) => format!("{name}.{}", ext(&full)),
        None => full.file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned()),
    };
    let at = |e: String| bad(c, format!("{}: {e}", full.display()));
    crate::model::PlacedImage::decode_picture(&name, bytes, pdf.then(|| page.unwrap_or(1))).map_err(at)
}

/// `page`, a PDF's page from 1, if given.
pub(super) fn page_param(c: &str, p: &Value) -> Result<Option<u32>, String> {
    match p.get("page") {
        v if absent(v) => Ok(None),
        Some(v) => match v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n >= 1) {
            Some(n) => Ok(Some(n)),
            None => Err(bad(c, format!("`page` is a PDF's page, from 1, not {v}"))),
        },
        None => Ok(None),
    }
}

pub(super) fn image(s: &mut Session, p: &Value) -> R {
    let c = "image";
    let m = &s.model;
    let sheet = !absent(p.get("sheet"));
    let (level, view) = if sheet {
        if !absent(p.get("view")) || !absent(p.get("level")) {
            return Err(bad(c, "a sheet picture takes only `sheet` for its placement"));
        }
        (table_view(c, m, p)?, None)
    } else if absent(p.get("view")) {
        (level_param(c, m, p, "level")?, None)
    } else {
        let (level, plan) = plan_param(c, m, p, "view")?;
        if !absent(p.get("level")) && level_param(c, m, p, "level")? != level {
            return Err(bad(c, "`view` is a plan of another level than `level`; give the one, or a plan of the other"));
        }
        (level, Some(plan.unwrap_or(level)))
    };
    let link = flag(c, p, "link")?;
    let at = point_opt(c, p, "at")?.unwrap_or(P2(0.0, 0.0));
    let page = page_param(c, p)?;
    let (id, picture, path, pdf) = match (string(c, p, "path")?, string(c, p, "picture")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `path`, a PNG, JPEG or WebP file, or `picture`, one the project holds; not both")),
        (None, None) => return Err(bad(c, "give `path`, a PNG, JPEG or WebP file, or `picture`, the id of one the project holds")),
        (None, Some(id)) => {
            if link {
                return Err(bad(c, "`link` keeps the file a picture comes from: give `path`"));
            }
            let held = m.images.get(&id).cloned().ok_or_else(|| bad(c, format!("the project holds no picture `{id}`")))?;
            let pdf = m.pdfs.get(&id).cloned();
            if page.is_some() && page != pdf.as_ref().map(crate::pdf_in::PdfDoc::page) {
                return Err(bad(c, "a held picture identifies a single page; give a PDF path to choose another page"));
            }
            (id, held, None, pdf)
        }
        (Some(path), None) => {
            let (picture, pdf) = read_picture(c, s, &path, page, string(c, p, "name")?.as_deref())?;
            let id = pdf.as_ref().map_or_else(|| picture.id(), crate::pdf_in::PdfDoc::picture_id);
            (id, picture, link.then_some(path), pdf)
        }
    };
    let paper = pdf.as_ref().map(crate::pdf_in::PdfDoc::paper);
    let (w, h) = picture.size();
    // A PDF's page at its paper's size at the plan's scale, so a drawing made at that scale lies true; a picture, 10 mm a pixel.
    let width = match (num(c, p, "width")?, paper) {
        (Some(w), _) => w,
        (None, Some([mm, _])) if sheet => mm,
        (None, Some([mm, _])) => mm * crate::graphics::scale_of(&s.model, view.unwrap_or(level)),
        (None, None) => w as f64 * 10.0,
    };
    let page = pdf.as_ref().map(crate::pdf_in::PdfDoc::page);
    let front = flag(c, p, "front")?;
    let snaps = flag(c, p, "snaps")?;
    let m = s.model_mut();
    if let Some(path) = &path {
        m.allow_image_file(path, page);
    }
    m.images.entry(id.clone()).or_insert(picture);
    if let Some(doc) = pdf {
        m.pdfs.entry(id.clone()).or_insert(doc);
    }
    let crop = serde_json::from_value(p["crop"].clone()).map_err(|e| bad(c, e.to_string()))?;
    let placed = crate::model::PlacedImage {
        external_only: false,
        manual_update: false,
        source_size: None,
        linked_image: None,
        angle: angle_param(c, p, "angle")?.map_or(0., crate::model::normalize_angle),
        crop,
        picture: id.clone(),
        level,
        at,
        width,
        view,
        path,
        page,
        front,
        flip_x: false,
        flip_y: false,
        snaps,
    };
    let height = placed.height(m);
    let missing = m.pdfs.get(&id).map(|d| d.missing_fonts().to_vec()).unwrap_or_default();
    let new = m.insert(Element::Image(placed));
    let mut out = json!({"id": new, "picture": id, "size": [w, h], "width": width, "height": height});
    if !missing.is_empty() {
        out["missing_fonts"] = json!(missing);
    }
    Ok(out)
}

pub(super) fn pdf_pages(s: &mut Session, p: &Value) -> R {
    let c = "pdf_pages";
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "`path`, a PDF, is required"))?;
    let full = beside(s, &path);
    let size = std::fs::metadata(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?.len();
    if size > crate::pdf_in::MAX_BYTES {
        return Err(bad(c, format!("{} is {size} bytes; a PDF is read up to {}", full.display(), crate::pdf_in::MAX_BYTES)));
    }
    let bytes = std::fs::read(&full).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    let pages = crate::pdf_in::pages(bytes).map_err(|e| bad(c, format!("{}: {e}", full.display())))?;
    let rows: Vec<Value> = pages.iter().enumerate().map(|(i, [w, h])| json!({"page": i + 1, "size": [w.round(), h.round()]})).collect();
    Ok(json!({"pages": rows}))
}

pub(super) fn reload_image(s: &mut Session, p: &Value) -> R {
    let c = "reload_image";
    let (im, label) = match (id_opt(c, p, "id")?, string(c, p, "master")?) {
        (Some(id), None) if absent(p.get("slot")) => {
            let Some(Element::Image(im)) = s.model.elements.get(id) else { return Err(bad(c, format!("element {id} is not an image"))) };
            (im, format!("image {id}"))
        }
        (None, Some(name)) => {
            let slot = count_opt(c, p, "slot", 0)?;
            let im = s
                .model
                .browser
                .masters
                .get(&name)
                .and_then(|layout| layout.settings.pictures.get(slot.checked_sub(1)?))
                .ok_or_else(|| bad(c, format!("no picture {slot} on master {name}")))?;
            (im, format!("picture {slot} on master {name}"))
        }
        _ => return Err(bad(c, "give an image id or a master and its one-based picture slot")),
    };
    let original = im.clone();
    let path = match (string(c, p, "path")?, &original.path) {
        (Some(path), _) => path,
        (None, Some(path)) if original.external_only => {
            s.model.image_path(&original, s.path.as_deref()).map_err(|e| bad(c, e))?;
            path.clone()
        }
        (None, Some(path)) => path.clone(),
        (None, None) => return Err(bad(c, format!("{label} isn't linked; give `path`, a file to reload it from"))),
    };
    // A PDF's page: the one asked for, else the one it was.
    let pdf = ext(Path::new(&path)) == "pdf";
    let page = if pdf { page_param(c, p)?.or(original.page).or(Some(1)) } else { page_param(c, p)? };
    let (picture, pdf) = read_picture(c, s, &path, page, None)?;
    let new = pdf.as_ref().map_or_else(|| picture.id(), crate::pdf_in::PdfDoc::picture_id);
    let m = s.model_mut();
    if p["path"].is_string() {
        m.allow_image_file(&path, page);
    }
    if original.external_only {
        let ids: Vec<_> = m
            .elements
            .iter()
            .filter_map(|(&id, e)| matches!(e, Element::Image(x) if original.same_image_source(x)).then_some(id))
            .collect();
        for &id in &ids {
            m.replace_image(id, path.clone(), page, picture.clone(), pdf.clone()).map_err(|e| bad(c, e))?;
        }
        let mut out = json!({"picture": new, "images": ids, "masters": []});
        if let Some(missing) = pdf.as_ref().map(|d| d.missing_fonts()).filter(|f| !f.is_empty()) {
            out["missing_fonts"] = json!(missing);
        }
        return Ok(out);
    }
    m.images.entry(new.clone()).or_insert(picture);
    if let Some(doc) = pdf {
        m.pdfs.entry(new.clone()).or_insert(doc);
    }
    // A linked page may have been cached on several dates. Replace
    // all its revisions together, preserving each placement and crop.
    let mut replaced = BTreeSet::new();
    let mut update = |im: &mut crate::model::PlacedImage| {
        if im.picture != new {
            replaced.insert(im.picture.clone());
        }
        im.picture.clone_from(&new);
        im.path = Some(path.clone());
        im.page = page;
    };
    let of_it: Vec<Id> =
        m.elements.iter().filter(|(_, e)| matches!(e, Element::Image(x) if original.same_image_source(x))).map(|(id, _)| *id).collect();
    for i in &of_it {
        if let Some(Element::Image(x)) = m.elements.get_mut(*i) {
            update(x);
        }
    }
    let mut masters = Vec::new();
    for (name, layout) in &mut m.browser.masters {
        for (i, im) in layout.settings.pictures.iter_mut().enumerate() {
            if original.same_image_source(im) {
                update(im);
                masters.push(json!({"master":name,"slot":i+1}));
            }
        }
    }
    if !replaced.is_empty() {
        let used = m.library_uses();
        for old in replaced {
            if !used.contains_key(&(LibKind::Picture, old.clone())) {
                m.images.remove(&old);
                m.pdfs.remove(&old);
            }
        }
    }
    let mut out = json!({"picture": new, "images": of_it, "masters": masters});
    if let Some(missing) = m.pdfs.get(&new).map(|d| d.missing_fonts()).filter(|f| !f.is_empty()) {
        out["missing_fonts"] = json!(missing);
    }
    Ok(out)
}

pub(super) fn import_cad(s: &mut Session, p: &Value) -> R {
    let c = "import_cad";
    let m = &s.model;
    let (level, view) = if absent(p.get("view")) {
        (level_param(c, m, p, "level")?, None)
    } else {
        let (level, plan) = plan_param(c, m, p, "view")?;
        if !absent(p.get("level")) && level_param(c, m, p, "level")? != level {
            return Err(bad(c, "`view` is a plan of another level than `level`; give the one, or a plan of the other"));
        }
        (level, Some(plan.unwrap_or(level)))
    };
    let link = flag(c, p, "link")?;
    let mut notes = Vec::new();
    let (name, cad, new) = match (string(c, p, "path")?, string(c, p, "cad")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `path`, a DXF file to bring in, or `cad`, a drawing the project holds; not both")),
        (None, None) => return Err(bad(c, "give `path`, a DXF file to bring in, or `cad`, the name of a drawing the project holds")),
        (None, Some(n)) => {
            let cad = m.cads.get(&n).cloned().ok_or_else(|| {
                let names: Vec<&str> = m.cads.keys().map(String::as_str).collect();
                let held = if names.is_empty() { "none".into() } else { names.join(", ") };
                bad(c, format!("the project holds no CAD drawing named `{n}` (it holds: {held})"))
            })?;
            (n, cad, false)
        }
        (Some(path), None) => {
            let source = Path::new(&path).file_name().map_or_else(|| path.clone(), |f| f.to_string_lossy().into_owned());
            let stem =
                Path::new(&path).file_stem().map_or_else(|| "Drawing".into(), |f| f.to_string_lossy().chars().take(MAX_TEXT).collect());
            let name = string(c, p, "name")?.unwrap_or(stem);
            if name.trim().is_empty() {
                return Err(bad(c, "a CAD drawing needs a `name`"));
            }
            if m.cads.contains_key(&name) {
                return Err(bad(
                    c,
                    format!(
                        "the project already holds a CAD drawing named `{name}`: place it again with `cad`, or bring this file in under another `name`"
                    ),
                ));
            }
            if m.cads.len() >= crate::cad::MAX_CADS {
                return Err(bad(
                    c,
                    format!("the project holds {} CAD drawings already; delete the imports of one first", crate::cad::MAX_CADS),
                ));
            }
            let (bytes, read_notes) = read_dxf_file(s, &path).map_err(|e| bad(c, e))?;
            notes = read_notes;
            let held: usize = m.cads.values().map(Cad::len).sum();
            if held + bytes.len() > crate::cad::MAX_HELD {
                return Err(bad(
                    c,
                    format!("the project's CAD drawings would hold {} bytes; it holds up to {}", held + bytes.len(), crate::cad::MAX_HELD),
                ));
            }
            let cad = Cad::new(&source, link.then_some(path.clone()), bytes).map_err(|e| bad(c, format!("{path}: {e}")))?;
            (name, cad, true)
        }
    };
    if link && !new {
        return Err(bad(c, "`link` is for a file brought in by `path`; a drawing the project holds stays as it's held"));
    }
    let dxf = cad.dxf();
    let scale = match (string(c, p, "units")?.as_deref(), num(c, p, "scale")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `units` or `scale`, not both")),
        (_, Some(k)) if crate::model::CAD_SCALE.contains(&k) => k,
        (_, Some(k)) => {
            let (lo, hi) = (crate::model::CAD_SCALE.start(), crate::model::CAD_SCALE.end());
            return Err(bad(c, format!("`scale` is mm to each of the drawing's units, from {lo} to {hi}, not {k}")));
        }
        (None | Some("auto"), None) => {
            let bulk = cad.bulk().unwrap_or_default();
            let (k, note) = auto_scale(&s.model, dxf.scale, &dxf.unit, (bulk[0] + bulk[1]) * 0.5);
            notes.extend(note);
            k
        }
        (Some(u), None) => cloud::unit(u).ok_or_else(|| bad(c, format!("`units` is auto, mm, cm, m, in or ft, not {u}")))?,
    };
    let unit_warning = (absent(p.get("units")) || string(c, p, "units")?.as_deref() == Some("auto"))
        && absent(p.get("scale"))
        && s.model.site().map().is_none()
        && looks_like_map(dxf.scale, (cad.bulk().unwrap_or_default()[0] + cad.bulk().unwrap_or_default()[1]) * 0.5) == Some(false);
    let file_unit = dxf.unit.clone();
    let bulk = cad.bulk().unwrap_or_default();
    let middle = (bulk[0] + bulk[1]) * 0.5;
    let acquire = flag(c, p, "acquire")?;
    let mut site = s.model.site().clone();
    let mut acquired = None;
    let (origin, at, angle, scale) = match string(c, p, "position")?.as_deref() {
        None | Some("center" | "centre") => {
            (middle, point_opt(c, p, "at")?.unwrap_or(P2(0.0, 0.0)), num(c, p, "angle")?.unwrap_or(0.0), scale)
        }
        Some("origin") => {
            // Its origin on `at`: refused where that puts the drawing past what a model reaches, saying how to bring it in.
            let at = point_opt(c, p, "at")?.unwrap_or(P2(0.0, 0.0));
            let here = [at.0 + middle.0 * scale, at.1 + middle.1 * scale, 0.0];
            if !(here[0].abs() <= MAX_COORD && here[1].abs() <= MAX_COORD) {
                return Err(bad(
                    c,
                    format!(
                        "{}; or place it by shared coordinates (`position`: shared), or by its middle (`position`: center) and then take the project's coordinates from it \
                         (`coordinates` with `acquire`)",
                        far_message(here)
                    ),
                ));
            }
            (P2(0.0, 0.0), at, num(c, p, "angle")?.unwrap_or(0.0), scale)
        }
        Some("shared") => {
            // Its file's coordinates are the map's: its middle goes where the active location puts it, turned and scaled to match.
            let q = [middle.0 * scale, middle.1 * scale, 0.0];
            if acquire {
                site.acquire(q);
                site.check().map_err(|e| bad(c, e))?;
                acquired = Some(site.location(s.model.coordinates.survey));
            }
            let here = site.to_internal(q);
            if !(here[0].abs() <= MAX_COORD && here[1].abs() <= MAX_COORD) {
                return Err(bad(c, far_message(here)));
            }
            (middle, P2(here[0], here[1]), -site.rotation, scale / site.scale)
        }
        Some(o) => {
            return Err(bad(
                c,
                format!(
                    "`position` is center (the middle of the drawing on `at`), origin (its origin on `at`) or shared (where its \
                     coordinates, the map's, put it by the active location), not {o}"
                ),
            ));
        }
    };
    let hidden: BTreeSet<String> = match p.get("layers") {
        None | Some(Value::Null) => off_layers(&cad),
        Some(Value::String(w)) if w == "visible" => off_layers(&cad),
        Some(Value::String(w)) if w == "all" => BTreeSet::new(),
        Some(Value::Array(_)) => {
            let keep: BTreeSet<String> = layer_list(c, p, "layers", &cad)?.into_iter().collect();
            dxf.layers.iter().filter(|l| !keep.contains(&l.name)).map(|l| l.name.clone()).collect()
        }
        Some(v) => {
            return Err(bad(
                c,
                format!("`layers` is visible (those the file has on and thawed), all, or a list of the layers to show, not {v}"),
            ));
        }
    };
    let colors = match string(c, p, "colors")? {
        None => Colors::Preserve,
        Some(n) => Colors::from_name(&n).ok_or_else(|| bad(c, format!("`colors` is preserve, invert or black, not {n}")))?,
    };
    // The unit it was read in: the one given, else its file's.
    let unit = match string(c, p, "units")?.filter(|u| u != "auto") {
        Some(u) => format!("{u} (its file says {})", dxf.unit),
        None if p.get("scale").is_some_and(|v| !v.is_null()) => format!("a scale of its own (its file says {})", dxf.unit),
        None if dxf.scale.is_some_and(|k| (k - scale).abs() > 1e-9) => format!("the map system's (its file says {})", dxf.unit),
        None if dxf.scale.is_some() => dxf.unit.clone(),
        None => format!("{} (read as mm unless `units` says)", dxf.unit),
    };
    if dxf.paper {
        notes.push("its model space draws nothing, so its paper space (the sheet laid out there) came in, in paper units".to_string());
    }
    let (entities, layers, far, left_out) = (dxf.entities.len(), dxf.layers.len(), cad.far(), dxf.left_out.clone());
    let elevations = crate::cad::elevations(&cad, scale);
    let source = cad.source().to_string();
    let m = s.model_mut();
    if new {
        m.cads.insert(name.clone(), cad);
    }
    if acquired.is_some() {
        m.set_site(site);
    }
    let id = m.insert(Element::CadImport(CadImport { cad: name.clone(), level, at, origin, scale, angle, view, hidden, colors }));
    let extents = m.cad_box(id);
    let mut reply = json!({
        "id": id, "cad": name, "source": source, "unit": unit, "scale": scale, "entities": entities, "layers": layers,
        "extents": extents, "far": far, "left_out": left_out, "elevations": elevations,
    });
    if !notes.is_empty() {
        reply["notes"] = json!(notes);
    }
    if let Some(l) = acquired {
        reply["acquired"] = json!(l);
    }
    if unit_warning {
        reply["warning"] = json!(format!(
            "its file says its units are {}, and its coordinates look like map coordinates: if they are in metres, bring it in \
             again with units m (Import units: m), or set the project's map system first and it is read in its unit",
            spelled(&file_unit)
        ));
    }
    if far > 0 {
        reply["warning"] = json!(format!(
            "{far} of its entities lie far from the rest of the drawing: they're drawn where they are, and left out of its extents. \
             Delete them in the program that made the drawing, or hide their layers"
        ));
    }
    Ok(reply)
}

/// An import's layers, and which it shows: in every view, or in one (its Visibility/Graphics' Imported Categories).
pub(super) fn cad_layers(s: &mut Session, p: &Value) -> R {
    let c = "cad_layers";
    let m = &s.model;
    let (id, ci) = cad_import(c, m, p)?;
    let cad = m.cads.get(&ci.cad).ok_or_else(|| bad(c, format!("the project holds no CAD drawing named `{}`", ci.cad)))?.clone();
    let (hide, show) = (layer_list(c, p, "hide", &cad)?, layer_list(c, p, "show", &cad)?);
    if let Some(both) = hide.iter().find(|h| show.contains(h)) {
        return Err(bad(c, format!("layer `{both}` is in `hide` and in `show`; give it in one")));
    }
    let name = ci.cad.clone();
    let mut hidden = ci.hidden.clone();
    let view = if absent(p.get("view")) { None } else { Some(view_param(c, m, p, false)?) };
    let in_view = match view {
        None => {
            hidden.extend(hide);
            for l in &show {
                hidden.remove(l);
            }
            if hidden != ci.hidden
                && let Some(Element::CadImport(ci)) = s.model_mut().elements.get_mut(id)
            {
                ci.hidden = hidden.clone();
            }
            None
        }
        Some(v) => {
            let mut g = graphics::graphics_of(m, v)
                .cloned()
                .ok_or_else(|| bad(c, format!("{} isn't a plan, a section, an elevation or a 3D view", view_title(m, v))))?;
            let was = g.layers.get(&name).cloned().unwrap_or_default();
            let mut now = was.clone();
            now.extend(hide);
            for l in &show {
                now.remove(l);
            }
            if now != was {
                not_dependent(c, m, v, "graphics")?;
                if now.is_empty() {
                    g.layers.remove(&name);
                } else {
                    g.layers.insert(name.clone(), now.clone());
                }
                g.check(m).map_err(|e| bad(c, e))?;
                set_graphics(s.model_mut(), v, g);
            }
            Some(now)
        }
    };
    Ok(json!({"id": id, "cad": name, "layers": layers_json(&cad, &hidden, in_view.as_ref())}))
}

/// A linked drawing read again from its file.
pub(super) fn reload_cad(s: &mut Session, p: &Value) -> R {
    let c = "reload_cad";
    let name = string(c, p, "cad")?.ok_or_else(|| bad(c, "`cad`, the name of a linked CAD drawing, is required"))?;
    let cad = s.model.cads.get(&name).cloned().ok_or_else(|| bad(c, format!("the project holds no CAD drawing named `{name}`")))?;
    // Reload From: another file, which the drawing is linked to from then on.
    let path = match string(c, p, "path")? {
        Some(path) => path,
        None => cad
            .path()
            .map(str::to_string)
            .ok_or_else(|| bad(c, format!("CAD drawing `{name}` isn't linked; give `path`, a file to reload it from")))?,
    };
    let (bytes, _) = read_dxf_file(s, &path).map_err(|e| bad(c, e))?;
    if cad.same_bytes(&bytes) {
        if cad.path() != Some(path.as_str()) {
            s.model_mut().cads.insert(name.clone(), cad.linked(Some(path)));
        }
        return Ok(json!({"cad": name, "changed": false}));
    }
    let new = Cad::new(cad.source(), Some(path.clone()), bytes).map_err(|e| bad(c, format!("{path}: {e}")))?;
    let entities = new.dxf().entities.len();
    s.model_mut().cads.insert(name.clone(), new);
    Ok(json!({"cad": name, "changed": true, "entities": entities}))
}

/// Every linked drawing read again, as opening a project does; those that couldn't be, as `{cad, error}`. A drawing whose file
/// is gone keeps what the project holds of it.
pub(super) fn relink_cads(s: &mut Session) -> Vec<Value> {
    let linked: Vec<(String, String)> = s.model.cads.iter().filter_map(|(n, cad)| Some((n.clone(), cad.path()?.to_string()))).collect();
    let mut failed = Vec::new();
    for (name, path) in linked {
        let read = read_dxf_file(s, &path).and_then(|(bytes, _)| {
            let held = s.model.cads.get(&name);
            if held.is_some_and(|h| h.same_bytes(&bytes)) {
                return Ok(None);
            }
            let source = held.map_or(name.as_str(), |h| h.source());
            Cad::new(source, Some(path.clone()), bytes).map(Some)
        });
        match read {
            Ok(Some(cad)) => {
                Arc::make_mut(&mut s.model).cads.insert(name, cad);
            }
            Ok(None) => {}
            Err(error) => failed.push(json!({"cad": name, "error": error})),
        }
    }
    failed
}

/// What of an import lies nearest a point: Revit's Query.
pub(super) fn cad_query(s: &mut Session, p: &Value) -> R {
    let c = "cad_query";
    let m = &s.model;
    let (id, ci) = cad_import(c, m, p)?;
    let at = point_req(c, p, "at")?;
    let reach = num(c, p, "reach")?.unwrap_or(100.0);
    if reach <= 0.0 {
        return Err(bad(c, format!("`reach` is how far from `at` to look, mm, above 0, not {reach}")));
    }
    let cad = m.cads.get(&ci.cad).ok_or_else(|| bad(c, format!("the project holds no CAD drawing named `{}`", ci.cad)))?;
    let Some((e, d)) = crate::cad::nearest(cad, ci, at, reach) else { return Ok(json!({"id": id, "found": false})) };
    let color = cad.color(e, Colors::Preserve).map(|c| json!([c.0, c.1, c.2]));
    let linetype = e.linetype.clone().or_else(|| cad.dxf().layer(&e.layer).map(|l| l.linetype.clone()));
    let mut reply = json!({
        "id": id, "found": true, "kind": crate::cad::kind(&e.shape), "layer": e.layer, "color": color,
        "linetype": linetype, "weight": e.weight, "distance": hundredth(d),
    });
    match &e.z {
        Some(crate::dxf::Z::Flat(z)) => reply["z"] = json!(hundredth(z * ci.scale)),
        Some(crate::dxf::Z::Each(each)) => reply["z"] = json!(each.iter().map(|z| hundredth(z * ci.scale)).collect::<Vec<_>>()),
        None => {}
    }
    Ok(reply)
}
