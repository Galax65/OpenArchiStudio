//! Disposable local derivatives of an exact project snapshot. Never read a
//! cache beside the input or use a file name or modification time as its key.
//! The application writes only completed snapshots, outside the document.

use super::{Arc, FACE_NAMES, Id, Look, Making, Model, P3, Ready, Rgb, Scene, Tri, bounds, textures};
use ring::{
    digest, hmac,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

const VERSION: &[u8] = b"OAS derived 1";
const MAX_SCENE: usize = 192 << 20;
const MAX_INPUTS: usize = 16 << 20;
const BLOCK: usize = 32 << 20;
const TOTAL: u64 = 768 << 20;
static OPEN: Mutex<Vec<(Weak<Model>, Project)>> = Mutex::new(Vec::new());
static WRITING: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
pub struct Project {
    dir: PathBuf,
    id: String,
    key: hmac::Key,
}

fn profile(event: &str) {
    if std::env::var("OPENARCHISTUDIO_GPU_PROFILE").is_ok_and(|v| v == "1") {
        eprintln!("profile: cache {event}");
    }
}

fn root() -> Option<PathBuf> {
    let path = if let Some(dir) = std::env::var_os("OPENARCHISTUDIO_CACHE_DIR") {
        PathBuf::from(dir)
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("OpenArchiStudio/cache")
    } else if let Some(dir) = std::env::var_os("XDG_CACHE_HOME") {
        PathBuf::from(dir).join("openarchistudio")
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(".cache/openarchistudio")
    };
    path.is_absolute().then(|| path.join("derived"))
}

fn create(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.write(true).create_new(true).open(path)
}

fn key(dir: &Path) -> Option<hmac::Key> {
    let path = dir.join("local.key");
    let mut bytes = [0u8; 32];
    match create(&path) {
        Ok(mut file) => {
            SystemRandom::new().fill(&mut bytes).ok()?;
            file.write_all(&bytes).ok()?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let mut file = File::open(path).ok()?;
            if file.metadata().ok()?.len() != 32 {
                return None;
            }
            file.read_exact(&mut bytes).ok()?;
        }
        _ => return None,
    }
    Some(hmac::Key::new(hmac::HMAC_SHA256, &bytes))
}

fn trim(dir: &Path) {
    let Ok(items) = fs::read_dir(dir) else { return };
    let mut entries = Vec::new();
    let mut size = 0u64;
    for item in items.flatten() {
        let path = item.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else { continue };
        if !name.starts_with("oas-") || !matches!(path.extension().and_then(|e| e.to_str()), Some("cache" | "tmp")) {
            continue;
        }
        let Ok(m) = item.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        let Ok(time) = m.modified() else { continue };
        if name.ends_with(".tmp") {
            if time.elapsed().is_ok_and(|d| d.as_secs() > 86400) {
                let _ = fs::remove_file(path);
            }
            continue;
        }
        size = size.saturating_add(m.len());
        entries.push((time, m.len(), path));
    }
    entries.sort_unstable();
    for (_, len, path) in entries {
        if size <= TOTAL {
            break;
        }
        if fs::remove_file(path).is_ok() {
            size = size.saturating_sub(len);
        }
    }
}

impl Project {
    pub fn for_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < (2 << 20) || std::env::var_os("OPENARCHISTUDIO_NO_CACHE").is_some() {
            return None;
        }
        Self::at(root()?, bytes)
    }

    fn at(dir: PathBuf, bytes: &[u8]) -> Option<Self> {
        fs::create_dir_all(&dir).ok()?;
        let key = key(&dir)?;
        let mut hash = digest::Context::new(&digest::SHA256);
        hash.update(VERSION);
        // Keep caches of different executable revisions and feature sets apart.
        let exe = fs::metadata(std::env::current_exe().ok()?).ok()?;
        hash.update(&exe.len().to_le_bytes());
        hash.update(&exe.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_nanos().to_le_bytes());
        hash.update(bytes);
        use std::fmt::Write as _;
        let mut id = String::with_capacity(64);
        for b in hash.finish().as_ref() {
            write!(id, "{b:02x}").ok()?;
        }
        Some(Self { dir, id, key })
    }

    fn path(&self, kind: &str) -> PathBuf {
        self.dir.join(format!("oas-{}-{kind}.cache", self.id))
    }

    fn auth(&self, kind: &str) -> hmac::Key {
        let key = hmac::sign(&self.key, format!("{}-{kind}", self.id).as_bytes());
        hmac::Key::new(hmac::HMAC_SHA256, key.as_ref())
    }

    fn read(&self, kind: &str, limit: usize) -> Option<Vec<u8>> {
        let path = self.path(kind);
        let file = File::open(&path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if len <= 32 || len > limit + 32 {
            return None;
        }
        let mut buf = Vec::new();
        buf.try_reserve_exact(len).ok()?;
        file.take(len as u64).read_to_end(&mut buf).ok()?;
        if buf.len() != len {
            return None;
        }
        let n = len - 32;
        if hmac::verify(&self.auth(kind), &buf[..n], &buf[n..]).is_err() {
            profile("invalid");
            return None;
        }
        buf.truncate(n);
        Some(buf)
    }

    fn write(&self, kind: &str, data: &[u8]) -> Option<()> {
        let path = self.path(kind);
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut f = create(&tmp).ok()?;
        let wrote = f.write_all(data).and_then(|()| f.write_all(hmac::sign(&self.auth(kind), data).as_ref()));
        drop(f);
        if wrote.is_err() {
            let _ = fs::remove_file(tmp);
            return None;
        }
        // Windows does not replace an existing destination on every filesystem.
        if fs::rename(&tmp, &path).is_err() {
            if self.read(kind, data.len()).is_none() {
                let _ = fs::remove_file(&path);
                if fs::rename(&tmp, &path).is_ok() {
                    trim(&self.dir);
                    return Some(());
                }
            }
            let _ = fs::remove_file(tmp);
            return None;
        }
        trim(&self.dir);
        Some(())
    }

    /// The weak reference expires on edit, including Arc::make_mut. Even
    /// a subsequent undo can only use the file for the exact old snapshot.
    pub fn bind(&self, m: &Arc<Model>) {
        if let Ok(mut open) = OPEN.lock() {
            open.retain(|(old, _)| old.strong_count() > 0);
            if open.len() >= 32 {
                open.remove(0);
            }
            open.push((Arc::downgrade(m), self.clone()));
        }
    }

    fn of(m: &Arc<Model>) -> Option<Self> {
        let id = Arc::downgrade(m);
        OPEN.lock().ok()?.iter().rev().find(|(k, _)| k.ptr_eq(&id)).map(|(_, c)| c.clone())
    }

    pub fn inputs(&self) -> Option<Inputs> {
        let bytes = self.read("inputs", MAX_INPUTS)?;
        let data = zstd::bulk::decompress(&bytes, MAX_INPUTS).ok()?;
        serde_json::from_slice(&data).ok()
    }

    pub fn remember_inputs(&self, m: &Model, warnings: Vec<String>) {
        let Some(materials) = crate::object::passed::passed(&m.objects, &|n| m.materials.contains_key(n)) else { return };
        let inputs = Inputs { values: m.resolved_inputs(), warnings, materials };
        if let Ok(bytes) = serde_json::to_vec(&inputs)
            && bytes.len() <= MAX_INPUTS
            && let Ok(data) = zstd::bulk::compress(&bytes, 1)
            && data.len() <= MAX_INPUTS
            && self.write("inputs", &data).is_some()
        {
            profile("inputs saved")
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Inputs {
    materials: BTreeMap<String, bool>,
    values: BTreeMap<String, Arc<BTreeMap<String, crate::object::Val>>>,
    warnings: Vec<String>,
}

impl Inputs {
    pub fn apply(self, m: &Model) -> Option<Vec<String>> {
        if !self.materials.iter().all(|(name, had)| m.materials.contains_key(name) == *had) {
            return None;
        }
        crate::object::passed::remember(&m.objects, self.materials);
        m.seed_resolved_inputs(self.values);
        profile("inputs hit");
        Some(self.warnings)
    }
}

// A stream of complete element runs. Save full precision world positions,
// surface identity and corner normals. Rebuild texture handles, plane
// numbering and shared instances through the same path as a fresh scene.
fn points(data: &mut Vec<u8>, p: [P3; 3]) {
    for x in p.into_iter().flatten() {
        data.extend_from_slice(&x.to_le_bytes());
    }
}

fn take<const N: usize>(data: &mut &[u8]) -> Option<[u8; N]> {
    let (a, b) = data.split_first_chunk::<N>()?;
    *data = b;
    Some(*a)
}
fn read_points(data: &mut &[u8]) -> Option<[P3; 3]> {
    let mut p = [[0.; 3]; 3];
    for x in p.iter_mut().flatten() {
        *x = f64::from_le_bytes(take(data)?);
        if !x.is_finite() {
            return None;
        }
    }
    Some(p)
}

fn encode(scene: &Scene) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut block = Vec::new();
    let mut encoder = zstd::bulk::Compressor::new(1).ok()?;
    let flush = |encoder: &mut zstd::bulk::Compressor<'_>, out: &mut Vec<u8>, block: &mut Vec<u8>| {
        if block.is_empty() {
            return Some(());
        }
        let bytes = encoder.compress(block).ok()?;
        if out.len() + bytes.len() + 4 > MAX_SCENE {
            return None;
        }
        out.extend_from_slice(&u32::try_from(bytes.len()).ok()?.to_le_bytes());
        out.extend_from_slice(&bytes);
        block.clear();
        Some(())
    };
    for span in &scene.spans {
        if span.at.len() > BLOCK / 192 {
            return None;
        }
        if block.len() + span.at.len() * 192 + 12 > BLOCK || block.len() > 2 << 20 {
            flush(&mut encoder, &mut out, &mut block)?;
        }
        block.extend_from_slice(&span.id.to_le_bytes());
        block.extend_from_slice(&u32::try_from(span.at.len()).ok()?.to_le_bytes());
        for i in span.at.clone() {
            let t = scene.tris.get(i)?;
            if t.owner != span.id {
                return None;
            }
            let Rgb(r, g, b) = t.color;
            block.extend_from_slice(&[r, g, b, scene.faces.code(i)]);
            for v in [t.tex, t.part, t.vis] {
                block.extend_from_slice(&v.to_le_bytes());
            }
            let normal = scene.smooth.get(i)?.as_deref();
            block.push(u8::from(t.face.is_some()) + 2 * u8::from(t.curve.is_some()) + 4 * u8::from(normal.is_some()));
            if let Some(face) = t.face {
                block.extend_from_slice(&face.to_le_bytes());
            }
            if let Some((id, k)) = t.curve {
                block.extend_from_slice(&id.to_le_bytes());
                block.extend_from_slice(&u32::try_from(k).ok()?.to_le_bytes());
            }
            points(&mut block, t.p);
            if let Some(n) = normal {
                points(&mut block, *n);
            }
        }
    }
    flush(&mut encoder, &mut out, &mut block)?;
    Some(out)
}

fn read_run(data: &mut &[u8], m: &Model) -> Option<Ready> {
    let id = Id::from_le_bytes(take(data)?);
    m.elements.get(id)?;
    let len = u32::from_le_bytes(take(data)?) as usize;
    if len == 0 || len > data.len() / 89 {
        return None;
    }
    let mut tris = Vec::with_capacity(len);
    let mut normals = Vec::with_capacity(len);
    let mut faces = Vec::with_capacity(len);
    for _ in 0..len {
        let [r, g, b, code] = take(data)?;
        FACE_NAMES.get(code as usize)?;
        faces.push(code);
        let tex = u32::from_le_bytes(take(data)?);
        let part = u32::from_le_bytes(take(data)?);
        let vis = u32::from_le_bytes(take(data)?);
        let [flags] = take(data)?;
        if flags > 7 {
            return None;
        }
        let face = if flags & 1 != 0 { Some(u32::from_le_bytes(take(data)?)) } else { None };
        let curve = if flags & 2 != 0 { Some((Id::from_le_bytes(take(data)?), u32::from_le_bytes(take(data)?) as usize)) } else { None };
        let p = read_points(data)?;
        normals.push(if flags & 4 != 0 { Some(read_points(data)?) } else { None });
        tris.push(Tri { owner: id, p, color: Rgb(r, g, b), face, curve, tex, part, vis });
    }
    let bounds = bounds(tris.iter().flat_map(|t| t.p))?;
    let textures = textures(&tris);
    Some(Ready { id, tris, faces, normals, bounds, textures })
}

fn decode(m: &Model, joins: u32, mut bytes: &[u8], cancel: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
    let mut made = Making::empty(m);
    use rayon::prelude::*;
    // Independent blocks decode in parallel. Bound transient memory and
    // preserve source order for deterministic plane and instance indices.
    let mut room = 1usize << 30;
    while !bytes.is_empty() {
        let mut blocks = Vec::new();
        while !bytes.is_empty() && blocks.len() < 4 {
            let n = u32::from_le_bytes(take(&mut bytes)?) as usize;
            let (block, rest) = bytes.split_at_checked(n)?;
            bytes = rest;
            blocks.push(block);
        }
        let read = |block: &&[u8]| {
            if cancel() {
                return None;
            }
            let bytes = zstd::bulk::decompress(block, BLOCK.min(room)).ok()?;
            let mut data = bytes.as_slice();
            let mut runs = Vec::new();
            while !data.is_empty() {
                if cancel() {
                    return None;
                }
                runs.push(read_run(&mut data, m)?);
            }
            Some((bytes.len(), runs))
        };
        let batch = blocks.par_iter().map(read).collect::<Option<Vec<_>>>()?;
        for (len, runs) in batch {
            room = room.checked_sub(len)?;
            for run in runs {
                if cancel() || made.spans.last().is_some_and(|s| s.id >= run.id) {
                    return None;
                }
                made.one(m, run);
            }
        }
    }
    made.shrink_to_fit();
    Scene::finish_scene(m, joins, made, cancel)
}

impl Scene {
    pub fn project_cancellable(m: &Arc<Model>, look: &Look, cancel: &(dyn Fn() -> bool + Sync)) -> Option<Arc<Self>> {
        let Some(project) = Project::of(m).filter(|_| crate::memory::free().is_some_and(|n| n > (2u64 << 30))) else {
            return Self::for_look_cancellable(m, look, cancel).map(Arc::new);
        };
        let kind = match look.model_options_id {
            Some(key) => format!("scene-{}-{key}", look.joins),
            None => format!("scene-{}", look.joins),
        };
        if let Some(bytes) = project.read(&kind, MAX_SCENE)
            && let Some(mut scene) = decode(m.with_geometry_options(look.model_options_id).as_ref(), look.joins, &bytes, cancel)
        {
            scene.model_options_id = look.model_options_id;
            profile("scene hit");
            return Some(Arc::new(scene));
        }
        profile("scene miss");
        let scene = Arc::new(Self::for_look_cancellable(m, look, cancel)?);
        if scene.tris.len() >= 10_000 && scene.tris.len() <= 5_000_000 && !cancel() && !WRITING.swap(true, Ordering::AcqRel) {
            let snapshot = Arc::clone(&scene);
            struct Release;
            impl Drop for Release {
                fn drop(&mut self) {
                    WRITING.store(false, Ordering::Release);
                }
            }
            let guard = Release;
            let _ = std::thread::Builder::new().name("scene-cache".into()).spawn(move || {
                let _guard = guard;
                if let Some(bytes) = encode(&snapshot)
                    && project.write(&kind, &bytes).is_some()
                {
                    profile("scene saved");
                }
            });
        }
        Some(scene)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_snapshot_only_and_corrupt_entries_are_misses() {
        let dir = std::env::temp_dir().join(format!(
            "oas-derived-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let store = Project::at(dir.clone(), b"first").unwrap();
        let other = Project::at(dir.clone(), b"second").unwrap();
        let mut m = Arc::new(Model::new("example"));
        store.bind(&m);
        assert!(Project::of(&m).is_some());
        Arc::make_mut(&mut m).name.push('!');
        assert!(Project::of(&m).is_none());
        let kind = "scene-0";
        store.write(kind, b"geometry").unwrap();
        assert_eq!(store.read(kind, 8).unwrap(), b"geometry");
        assert!(store.read(kind, 7).is_none());
        fs::copy(store.path(kind), other.path(kind)).unwrap();
        assert!(other.read(kind, 8).is_none());
        fs::copy(store.path(kind), store.path("scene-1")).unwrap();
        assert!(store.read("scene-1", 8).is_none());
        let mut data = fs::read(store.path(kind)).unwrap();
        data[4] ^= 0x40;
        fs::write(store.path(kind), data).unwrap();
        assert!(store.read(kind, 8).is_none());
        store.write(kind, b"repaired").unwrap();
        assert_eq!(store.read(kind, 8).unwrap(), b"repaired");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scene_round_trip_preserves_pick_faces_curve_and_plane() {
        let m = Model::new("example");
        let id = *m.elements.keys().next().unwrap();
        let p = [[0., 0., 0.], [1.5, 2., 0.], [3., 0., 4.]];
        let tri = Tri { owner: id, p, color: Rgb(1, 2, 3), face: Some(1), curve: Some((id, 2)), tex: 0, part: 0, vis: 0 };
        let normals = Some([[0., 0., 1.]; 3]);
        let mut made = Making::empty(&m);
        made.one(
            &m,
            Ready {
                id,
                tris: vec![tri],
                faces: vec![1],
                normals: vec![normals],
                bounds: bounds(p.into_iter()).unwrap(),
                textures: Default::default(),
            },
        );
        let scene = Scene::finish_scene(&m, 0, made, &|| false).unwrap();
        let bytes = encode(&scene).unwrap();
        assert!(decode(&m, 0, &bytes, &|| true).is_none());
        assert!(decode(&m, 0, &bytes[1..], &|| false).is_none());
        let restored = decode(&m, 0, &bytes, &|| false).unwrap();
        assert_eq!(scene.tris.get(0), restored.tris.get(0));
        assert_eq!(scene.planes, restored.planes);
        assert_eq!(scene.smooth, restored.smooth);
        assert_eq!(scene.faces.code(0), restored.faces.code(0));
    }
}
