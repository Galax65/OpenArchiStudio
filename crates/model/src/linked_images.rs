//! External placements have a size even when their source is unavailable.
//! Their pixels and PDF pages are never library assets or serialized fields.
use crate::library::Kind;
use crate::memory::Budget;
use crate::model::{Element, Guid, Id, MAX_COORD, MAX_TEXT, Model, PlacedImage};
use crate::pdf_in::{self, PdfDoc};
use crate::texture::{self, Picture};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// Rights are scoped to the user's profile, document identity and exact file.
/// A copy of the project cannot grant itself access by copying an element's fields.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Permissions(BTreeSet<(String, Option<u32>)>);

#[derive(serde::Serialize, serde::Deserialize)]
struct Choices {
    project: PathBuf,
    uid: u64,
    files: Permissions,
}

impl Choices {
    fn file(project: &Path, uid: u64) -> Option<PathBuf> {
        use std::hash::{Hash, Hasher};
        let home = |name| std::env::var_os(name).filter(|s| !s.is_empty()).map(PathBuf::from);
        let root = if cfg!(windows) {
            home("LOCALAPPDATA")?.join("OpenArchiStudio")
        } else if cfg!(target_os = "macos") {
            home("HOME")?.join("Library/Application Support/OpenArchiStudio")
        } else {
            home("XDG_STATE_HOME").or_else(|| home("HOME").map(|d| d.join(".local/state")))?.join("openarchistudio")
        };
        if !root.is_absolute() || network(&root) || network(project) {
            return None;
        }
        // The hash only names a file. Always compare both fields on read.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        project.hash(&mut h);
        Some(root.join("image-links").join(format!("{uid:016x}-{:016x}.json", h.finish())))
    }

    fn read(path: &Path, project: &Path, uid: u64) -> Option<Permissions> {
        let max = (texture::MAX_IMAGES * (MAX_TEXT * 6 + 64) + 32_768) as u64;
        let file = std::fs::File::open(path).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() > max {
            return None;
        }
        let mut data = Vec::new();
        file.take(max + 1).read_to_end(&mut data).ok()?;
        Self::decode(&data, project, uid)
    }

    fn decode(data: &[u8], project: &Path, uid: u64) -> Option<Permissions> {
        let grant = serde_json::from_slice::<Self>(data).ok()?;
        (grant.uid == uid && grant.project == project && grant.files.0.len() <= texture::MAX_IMAGES).then_some(grant.files)
    }
}

fn network(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.starts_with("//") || s.starts_with(r"\\")
}

#[derive(Debug, PartialEq)]
pub struct LinkedImage {
    key: String,
    picture: Picture,
    page: Option<PdfDoc>,
}

#[derive(Default)]
struct Changes {
    updates: Vec<(Id, Arc<LinkedImage>)>,
    warnings: Vec<String>,
}

impl LinkedImage {
    fn new(picture: Picture, page: Option<PdfDoc>) -> Self {
        let key = page.as_ref().map_or_else(|| picture.id(), PdfDoc::picture_id);
        Self { key, picture, page }
    }

    fn size(&self) -> [f64; 2] {
        self.page.as_ref().map_or_else(
            || {
                let (w, h) = self.picture.size();
                [w as f64, h as f64]
            },
            PdfDoc::paper,
        )
    }
}

impl PlacedImage {
    pub fn source_picture<'a>(&'a self, model: &'a Model) -> Option<&'a Picture> {
        if self.external_only { Some(&self.linked_image.as_ref()?.picture) } else { model.images.get(&self.picture) }
    }

    pub fn source_page<'a>(&'a self, model: &'a Model) -> Option<&'a PdfDoc> {
        if self.external_only { self.linked_image.as_ref()?.page.as_ref() } else { model.pdfs.get(&self.picture) }
    }

    pub fn missing(&self, model: &Model) -> bool {
        self.source_picture(model).is_none()
    }

    pub(crate) fn valid_link(&self, model: &Model) -> bool {
        if !self.external_only {
            return self.source_size.is_none() && self.linked_image.is_none();
        }
        !self.manual_update
            && self.path.as_deref().is_some_and(|s| !s.trim().is_empty())
            && !self.picture.is_empty()
            && self.picture.len() <= MAX_TEXT
            && self.page != Some(0)
            && self.source_size.is_some_and(|s| s.iter().all(|&d| d > 0. && d <= MAX_COORD))
            && self.height(model).is_some_and(|h| h > 0. && h <= MAX_COORD)
    }

    fn attach(&mut self, data: Arc<LinkedImage>) {
        self.picture.clone_from(&data.key);
        self.source_size = Some(data.size());
        self.linked_image = Some(data);
    }

    /// Decode only the image formats supported by the normal placement command.
    pub fn decode_picture(name: &str, bytes: Vec<u8>, page: Option<u32>) -> Result<(Picture, Option<PdfDoc>), String> {
        if let Some(page) = page {
            let (picture, _, _) = pdf_in::page(name, bytes.clone(), page as usize)?;
            let doc = PdfDoc::new(name, bytes, page)?;
            Ok((picture, Some(doc)))
        } else {
            Ok((Picture::import_at(name, &bytes, texture::MAX_PLACED_SIDE)?, None))
        }
    }

    /// Only descendants of the selected project directory can be opened on
    /// the authority of a project. No path traversal, UNC, ADS, devices or
    /// redirecting components. An explicit file choice can point elsewhere.
    fn local_path(&self, project: Option<&Path>, approved: bool) -> Result<Option<PathBuf>, String> {
        let denied = "select the local picture or PDF file to reload this link";
        let path = Path::new(self.path.as_deref().ok_or(denied)?);
        if network(path) || project.is_some_and(network) {
            return Err(denied.into());
        }
        let absolute;
        let directory = if approved && path.is_absolute() {
            path.ancestors().last().ok_or(denied)?
        } else {
            absolute = std::path::absolute(project.ok_or(denied)?).map_err(|_| denied)?;
            absolute.parent().ok_or(denied)?
        };
        let relative = if path.is_absolute() { path.strip_prefix(directory).map_err(|_| denied)? } else { path };
        let ext = relative.extension().and_then(|s| s.to_str()).ok_or(denied)?.to_ascii_lowercase();
        if !(matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") && self.page.is_none() || ext == "pdf" && self.page.is_some()) {
            return Err(denied.into());
        }
        for component in relative.components() {
            if component == Component::CurDir {
                continue;
            }
            let Component::Normal(name) = component else { return Err(denied.into()) };
            let text = name.to_str().ok_or(denied)?;
            let stem = text.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
            if text.contains([':', '\\', '\0'])
                || text.ends_with([' ', '.'])
                || matches!(stem.as_str(), "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$")
                || (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.chars().count() == 4 && stem.ends_with(char::is_numeric)
            {
                return Err(denied.into());
            }
        }
        // Check the entire name before probing the disk. A missing parent
        // must not turn a forbidden path into a permitted missing source.
        let mut file = directory.to_owned();
        for component in relative.components() {
            if component == Component::CurDir {
                continue;
            }
            file.push(component);
            let metadata = match std::fs::symlink_metadata(&file) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(_) => return Err(denied.into()),
            };
            if !metadata.is_file() && !metadata.is_dir() {
                return Err(denied.into());
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                // Reparse points, offline files and recall-on-access placeholders.
                if metadata.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) != 0 {
                    return Err(denied.into());
                }
            }
        }
        Ok(Some(file))
    }
}

impl Model {
    /// Called only after decoding the path supplied by a user, never on a path
    /// taken from an opened project or an automatic refresh.
    pub fn allow_image_file(&mut self, path: &str, page: Option<u32>) {
        let p = Path::new(path);
        if p.is_absolute() && !network(p) && path.len() <= MAX_TEXT {
            self.image_permissions.0.insert((path.to_owned(), page));
        }
    }

    pub fn image_path(&self, image: &PlacedImage, project: Option<&Path>) -> Result<PathBuf, String> {
        self.image_path_status(image, project)?.ok_or_else(|| "linked image not found".into())
    }

    /// A missing file is different from a name that this document may not access.
    pub fn image_path_status(&self, image: &PlacedImage, project: Option<&Path>) -> Result<Option<PathBuf>, String> {
        let approved = image.path.as_ref().is_some_and(|p| self.image_permissions.0.contains(&(p.clone(), image.page)));
        image.local_path(project, approved)
    }

    /// Persist only grants actually used by linked placements. Keep these
    /// beside user settings, never beside the project or in an archive.
    pub fn remember_image_files(&self, project: &Path) -> Result<(), String> {
        let project = std::path::absolute(project).map_err(|e| e.to_string())?;
        let Some(file) = Choices::file(&project, self.uid) else { return Ok(()) };
        if self.image_permissions.0.is_empty() && !file.exists() {
            return Ok(());
        }
        let mut files = Permissions::default();
        for e in self.elements.values() {
            if let Element::Image(im) = e
                && let Some(path) = &im.path
                && !project.parent().is_some_and(|d| Path::new(path).starts_with(d))
                && let Some(choice) = self.image_permissions.0.get(&(path.clone(), im.page))
            {
                files.0.insert(choice.clone());
            }
        }
        if files.0.is_empty() && !file.exists() {
            return Ok(());
        }
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let data = serde_json::to_vec(&Choices { project, uid: self.uid, files }).map_err(|e| e.to_string())?;
        crate::project_file::write(&file, &data)
    }

    fn image_at(&self, id: Id) -> Result<PlacedImage, String> {
        match self.elements.get(id) {
            Some(Element::Image(im)) => Ok(im.clone()),
            _ => Err(format!("element {id} is not an image")),
        }
    }

    /// Update a single placement. Only the last non-external use can release
    /// an old asset. The library visitor includes materials and layout masters.
    fn put_image(&mut self, id: Id, image: PlacedImage, data: Arc<LinkedImage>) -> Result<(), String> {
        let was = self.image_at(id)?;
        let release = !was.external_only && (image.external_only || was.picture != data.key);
        self.set_image_data(id, image, data)?;
        if release {
            self.release_pictures(BTreeSet::from([was.picture]));
        }
        Ok(())
    }

    fn set_image_data(&mut self, id: Id, mut image: PlacedImage, data: Arc<LinkedImage>) -> Result<(), String> {
        if image.external_only {
            image.attach(data);
            if !image.valid_link(self) || !image.valid_crop(self) {
                return Err(format!("image {id} needs a linked file and valid dimensions"));
            }
        } else {
            image.picture.clone_from(&data.key);
            image.source_size = None;
            image.linked_image = None;
            self.images.entry(data.key.clone()).or_insert_with(|| data.picture.clone());
            if let Some(doc) = &data.page {
                self.pdfs.entry(data.key.clone()).or_insert_with(|| doc.clone());
            }
        }
        if let Some(Element::Image(slot)) = self.elements.get_mut(id) {
            *slot = image;
        }
        Ok(())
    }

    fn release_pictures(&mut self, candidates: BTreeSet<String>) {
        let used = self.library_uses();
        for key in candidates {
            if !used.contains_key(&(Kind::Picture, key.clone())) {
                self.images.remove(&key);
                self.pdfs.remove(&key);
            }
        }
    }

    pub fn set_image_update(&mut self, id: Id, external_only: Option<bool>, manual_update: Option<bool>) -> Result<(), String> {
        let mut image = self.image_at(id)?;
        let manual = manual_update.unwrap_or(image.manual_update);
        let external = external_only.unwrap_or(image.external_only && !manual);
        if external && manual {
            return Err("manual updates require a copy in the project".into());
        }
        image.manual_update = manual;
        if external == image.external_only {
            if let Some(Element::Image(slot)) = self.elements.get_mut(id) {
                slot.manual_update = manual;
            }
            return Ok(());
        }
        let data = if external {
            let picture = self.images.get(&image.picture).ok_or("missing stored picture")?.clone();
            Arc::new(LinkedImage { key: image.picture.clone(), picture, page: self.pdfs.get(&image.picture).cloned() })
        } else {
            image.linked_image.take().ok_or("reload the missing picture before storing it in the project")?
        };
        image.external_only = external;
        self.put_image(id, image, data)
    }

    pub fn replace_image(&mut self, id: Id, path: String, page: Option<u32>, picture: Picture, pdf: Option<PdfDoc>) -> Result<(), String> {
        if path.trim().is_empty() || path.len() > MAX_TEXT || page != pdf.as_ref().map(PdfDoc::page) {
            return Err("invalid picture link or page".into());
        }
        let mut image = self.image_at(id)?;
        image.path = Some(path);
        image.page = page;
        self.put_image(id, image, Arc::new(LinkedImage::new(picture, pdf)))
    }

    /// Run only when opening a local document, after checking the model.
    /// Bare JSON deserialization never grants access to the file system.
    pub fn load_linked_images(&mut self, project: &Path, budget: &Budget) -> Result<Vec<String>, String> {
        if let Ok(absolute) = std::path::absolute(project)
            && let Some(file) = Choices::file(&absolute, self.uid)
            && let Some(permissions) = Choices::read(&file, &absolute, self.uid)
        {
            self.image_permissions = permissions;
        }
        let ids = self.automatic_images(|_| true);
        let changes = self.image_changes(&ids, Some(project), budget, &|| false)?;
        self.apply_images(changes.updates, true)?;
        Ok(changes.warnings)
    }

    /// Only actual placements can request a refresh. Import-only pictures
    /// and approved manual copies keep exactly what was saved.
    fn automatic_images(&self, includes: impl Fn(&PlacedImage) -> bool) -> Vec<Id> {
        self.elements
            .iter()
            .filter_map(|(&id, e)| match e {
                Element::Image(im) if im.path.is_some() && !im.manual_update && includes(im) => Some(id),
                _ => None,
            })
            .collect()
    }

    pub fn published_image_views(&self, name: &str) -> impl Iterator<Item = Guid> {
        self.publish_sets
            .get(name)
            .into_iter()
            .flat_map(|set| &set.folders)
            .flat_map(|folder| &folder.entries)
            .filter_map(|entry| self.print_sets.get(&entry.print_set))
            .flat_map(|set| set.views.iter().copied())
    }

    /// Screen and print work from a snapshot. Never change the editable
    /// session or create an undo step just because the user displayed a page.
    /// The flag tells the paper cache to recheck its files on reactivation.
    pub fn drawing_images(
        self: &Arc<Self>,
        views: impl IntoIterator<Item = Guid>,
        project: Option<&Path>,
        cancelled: &dyn Fn() -> bool,
    ) -> (Arc<Model>, bool) {
        let mut selected: BTreeSet<_> = views.into_iter().collect();
        if selected.is_empty() || cancelled() {
            return (Arc::clone(self), false);
        }
        if selected.iter().any(|g| self.sheet(*g).is_some()) {
            for e in self.elements.values() {
                if let Element::Viewport(v) = e
                    && selected.contains(&v.sheet)
                    && !v.manual_update
                {
                    selected.insert(v.view);
                }
            }
        }
        let levels: BTreeSet<_> = selected.iter().filter_map(|g| self.plan_level(*g)).map(|id| self.guid(id)).collect();
        let ids = self.automatic_images(|im| {
            im.view.map_or_else(|| selected.contains(&im.level) || levels.contains(&im.level), |v| selected.contains(&v))
        });
        if ids.is_empty() {
            return (Arc::clone(self), false);
        }
        if let Ok(changes) = self.image_changes(&ids, project, &Budget::none(), cancelled)
            && !changes.updates.is_empty()
            && !cancelled()
        {
            let mut snapshot = (**self).clone();
            if snapshot.apply_images(changes.updates, false).is_ok() {
                return (Arc::new(snapshot), true);
            }
        }
        (Arc::clone(self), true)
    }

    fn apply_images(&mut self, updates: Vec<(Id, Arc<LinkedImage>)>, opening: bool) -> Result<(), String> {
        let mut retired = BTreeSet::new();
        for (id, data) in updates {
            let image = self.image_at(id)?;
            if opening && !image.external_only {
                retired.insert(image.picture.clone());
            }
            self.set_image_data(id, image, data)?;
        }
        if !retired.is_empty() {
            // Do the expensive shared-use scan only once per document.
            self.release_pictures(retired);
            self.sync_library();
        }
        Ok(())
    }

    fn image_changes(&self, ids: &[Id], project: Option<&Path>, budget: &Budget, cancelled: &dyn Fn() -> bool) -> Result<Changes, String> {
        let mut changes = Changes::default();
        let mut missing = 0;
        let mut seen = BTreeMap::new();
        let mut added = BTreeSet::new();
        let mut remaining = budget.left().unwrap_or(u64::MAX).min(512 << 20);
        for &id in ids {
            if cancelled() {
                return Err("cancelled".into());
            }
            budget.check()?;
            let mut image = self.image_at(id)?;
            let result = (|| -> Result<(), String> {
                let key = (image.path.clone(), image.page);
                if seen.len() >= texture::MAX_IMAGES && !seen.contains_key(&key) {
                    return Err("too many linked pictures".into());
                }
                let data = seen.entry(key).or_insert_with(|| match self.image_path_status(&image, project) {
                    Ok(Some(file)) => load(&file, image.page, &mut remaining).map(Some),
                    Ok(None) => Err("linked image not found".into()),
                    // An imported embedded drawing can name a file from a
                    // different workstation. Its path grants no read access.
                    Err(_) => Ok(None),
                });
                let Some(data) = data.clone()? else {
                    if image.external_only {
                        return Err("select the local picture or PDF file to reload this link".into());
                    }
                    return Ok(());
                };
                if image.picture == data.key && !image.missing(self) {
                    return Ok(());
                }
                // Validate the changed aspect and crop before replacing a stored
                // version. Failure must not make an otherwise valid project fail.
                let stored = !image.external_only;
                image.external_only = true;
                image.attach(Arc::clone(&data));
                if !image.valid_link(self) || !image.valid_crop(self) {
                    return Err("invalid size or crop for the changed source".into());
                }
                if stored && !self.images.contains_key(&data.key) && !added.contains(&data.key) {
                    if self.images.len() + added.len() >= texture::MAX_IMAGES {
                        return Err("picture limit reached, keeping the stored revision".into());
                    }
                    added.insert(data.key.clone());
                }
                changes.updates.push((id, data));
                Ok(())
            })();
            if let Err(why) = result {
                missing += 1;
                if missing <= 16 {
                    changes.warnings.push(format!("image {id}: {why}"));
                }
            }
        }
        if missing > 16 {
            changes.warnings.push(format!("{} more linked images were unavailable", missing - 16));
        }
        budget.check()?;
        Ok(changes)
    }
}

fn load(file: &Path, page: Option<u32>, remaining: &mut u64) -> Result<Arc<LinkedImage>, String> {
    let file_error = "linked image not available";
    let too_large = "linked images exceed the automatic load budget";
    let max = if page.is_some() { pdf_in::MAX_BYTES } else { texture::MAX_BYTES as u64 };
    let name = file.file_name().and_then(|s| s.to_str()).ok_or(file_error)?;
    let input = std::fs::File::open(file).map_err(|_| file_error)?;
    let meta = input.metadata().map_err(|_| file_error)?;
    if !meta.is_file() || meta.len() > max.min(*remaining) {
        return Err(too_large.into());
    }
    let mut bytes = Vec::new();
    input.take(meta.len() + 1).read_to_end(&mut bytes).map_err(|_| file_error)?;
    if bytes.len() as u64 != meta.len() {
        return Err(file_error.into());
    }
    *remaining -= meta.len();
    let (picture, pdf) = PlacedImage::decode_picture(name, bytes, page)?;
    let (w, h) = picture.size();
    // Include the decoded page, not just its usually much smaller PDF stream.
    let mut retained = (w * h * 4 + picture.file().len()) as u64;
    if let Some(doc) = &pdf {
        use pdf_in::Item;
        retained += (doc.drawing().items.capacity() * std::mem::size_of::<Item>()) as u64;
        for item in &doc.drawing().items {
            retained += match item {
                Item::Image { rgba, .. } => rgba.capacity(),
                Item::Fill { rings, .. } => {
                    rings.capacity() * std::mem::size_of::<Vec<[f32; 2]>>() + rings.iter().map(|r| r.capacity() * 8).sum::<usize>()
                }
                Item::Stroke { lines, dash, .. } => {
                    lines.capacity() * std::mem::size_of::<(Vec<[f32; 2]>, bool)>()
                        + lines.iter().map(|(r, _)| r.capacity() * 8).sum::<usize>()
                        + dash.as_ref().map_or(0, |d| d.capacity() * 4)
                }
            } as u64;
        }
    }
    if retained > *remaining {
        *remaining = 0;
        return Err(too_large.into());
    }
    *remaining -= retained;
    Ok(Arc::new(LinkedImage::new(picture, pdf)))
}

#[test]
fn external_image_permission_belongs_to_one_project_file_and_selected_page() -> Result<(), String> {
    let root = std::env::temp_dir();
    let project = root.join("work").join("drawing.arch");
    let path = root.join("references").join("plans.pdf").to_string_lossy().into_owned();
    let mut m = Model::new("Drawings");
    m.allow_image_file(&path, Some(2));
    let data =
        serde_json::to_vec(&Choices { project: project.clone(), uid: m.uid, files: m.image_permissions }).map_err(|why| why.to_string())?;
    let grant = Choices::decode(&data, &project, m.uid).ok_or("lost the choice of a local file")?;
    assert!(grant.0.contains(&(path.clone(), Some(2))));
    assert!(!grant.0.contains(&(path.clone(), Some(1))));
    assert!(!grant.0.contains(&(format!("{path}.pdf"), Some(2))));
    assert!(Choices::decode(&data, &root.join("copy.arch"), m.uid).is_none());
    assert!(Choices::decode(&data, &project, m.uid ^ 1).is_none());
    assert!(Choices::decode(&data[..data.len() / 2], &project, m.uid).is_none());
    Ok(())
}
