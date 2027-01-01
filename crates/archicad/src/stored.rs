//! Source files embedded inside a placed drawing's compressed display data.
//! Do not look up the external path or execute any display instructions.
use super::*;
use flate2::read::ZlibDecoder;
use openarchistudio_core::{
    geom::P2,
    model::{Element, PlacedImage},
    pdf_in::PdfDoc,
    texture::{MAX_PLACED_SIDE, Picture},
};
use std::io::Read;

struct Asset {
    picture: String,
    page: Option<u32>,
    // Original drawing coordinates in metres, relative to its origin.
    bounds: [f64; 4],
}

pub(super) struct Stored {
    assets: HashMap<Id, Asset>,
    budget: openarchistudio_core::memory::Budget,
}

impl Stored {
    pub(super) fn new() -> Result<Self> {
        let budget = openarchistudio_core::memory::Budget::start(0, 1)?.unwrap_or_else(openarchistudio_core::memory::Budget::none);
        Ok(Self { assets: HashMap::new(), budget })
    }

    fn inflate(&mut self, v: Data<'_>, progress: &Progress) -> Result<Vec<u8>> {
        let n = v.int(69)?;
        require(n <= v.0.len().saturating_sub(73) / 6, "drawing clip count")?;
        let mut i = 73;
        for k in 0..n {
            if k % 1024 == 0 {
                progress.check()?;
            }
            let len = v.int(i + 2)?;
            v.bytes(i + 6, len)?;
            i += 6 + len;
        }
        let size = v.int(i)?.checked_sub(i - 47).ok_or("drawing size")?;
        require(v.byte(i + 8)? == 1, "unsupported drawing compression")?;
        let packed = v.bytes(i + 13, v.int(i + 9)?)?;
        // DEFLATE can encode at most 258 bytes per length/distance pair
        // (at least two bits). Do not allocate the declared size up front.
        require(size <= packed.len().saturating_mul(1032), "impossible drawing expansion")?;
        let mut stream = ZlibDecoder::new(packed);
        let mut decoded = Vec::new();
        let mut page = [0u8; 65536];
        loop {
            self.budget.check()?;
            progress.check()?;
            let n = stream.read(&mut page).map_err(|e| format!("drawing compression {e}"))?;
            if n == 0 {
                break;
            }
            require(n <= size.saturating_sub(decoded.len()), "drawing overflow")?;
            if decoded.capacity() - decoded.len() < n {
                let more = (size - decoded.len()).min(decoded.len().max(page.len()));
                let more = more.min(self.budget.left().unwrap_or(u64::MAX).min(usize::MAX as u64) as usize);
                require(more >= n, "drawing memory budget")?;
                decoded.try_reserve_exact(more).map_err(|e| e.to_string())?;
            }
            decoded.extend_from_slice(&page[..n]);
        }
        require(decoded.len() == size, "truncated drawing")?;
        Ok(decoded)
    }
}

// A length-prefixed source follows a variable style table. Check signatures,
// byte extents and its own local bounds before asking a codec to read it.
fn source<'a>(v: Data<'a>, progress: &Progress) -> Result<(&'a [u8], [f64; 4])> {
    for p in 44..v.0.len() {
        if p % 65536 == 0 {
            progress.check()?;
        }
        let rest = &v.0[p..];
        if !rest.starts_with(b"%PDF-") && !rest.starts_with(b"\x89PNG\r\n\x1a\n") && !rest.starts_with(b"\xff\xd8\xff") {
            continue;
        }
        let Ok(file) = v.bytes(p, v.int(p - 4)?) else { continue };
        if file.len() < 16 {
            continue;
        }
        let [x, y, a, b] = [v.number(p - 44)?, v.number(p - 36)?, v.number(p - 28)?, v.number(p - 20)?];
        require(a > x && b > y, "drawing source bounds")?;
        return Ok((file, [x, y, a, b]));
    }
    Err("missing drawing source".into())
}

/// The drawing reference carries the original path, independently of
/// the cached display data. Read the two sized strings inside the
/// reference block only. Never resolve a path while importing a PLN.
fn source_path(v: Data<'_>, id: Id, pdf: bool) -> Result<String> {
    let fields = Data(v.bytes(39, v.int(35)?)?);
    require(fields.short(0)? == 0x108 && fields.int(2)? + 6 == fields.0.len(), "drawing reference version")?;
    require(fields.id(23)? == id && fields.short(60)? == 1, "drawing reference")?;
    let title = fields.int(62)?;
    require(title <= 65536, "drawing title length")?;
    // The title ends at byte 66 + 2 * title. Style flags and five
    // double-precision placement values precede the next string.
    let at = 66 + 2 * title + 48;
    require(fields.short(at - 2)? == 1, "drawing path field")?;
    let path = fields.text(at)?;
    require(
        !path.trim().is_empty() && path.len() <= openarchistudio_core::model::MAX_TEXT && !path.chars().any(char::is_control),
        "drawing path",
    )?;
    let kind = fields.short(at + 8 + 2 * fields.int(at)?)?;
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    require(
        matches!((kind, pdf, ext.as_str()), (0x802c, true, "pdf") | (0x8030, false, "png") | (0x8032, false, "jpg" | "jpeg")),
        "drawing source format",
    )?;
    Ok(path)
}

impl Project<'_> {
    fn load_asset(&mut self, stored: &mut Stored, key: Id) -> Result<Asset> {
        let data = stored.inflate(self.db.get(key), self.progress)?;
        let (file, bounds) = source(Data(&data), self.progress)?;
        let title = format!("Drawing {:08x}", key >> 96);
        let (pic, doc) = if file.starts_with(b"%PDF-") {
            let (pic, _, count) = openarchistudio_core::pdf_in::page(&title, file.to_vec(), 1)?;
            require(count == 1, "multi-page drawing needs page selection")?;
            (pic, Some(PdfDoc::new(&title, file.to_vec(), 1)?))
        } else {
            (Picture::import_at(&title, file, MAX_PLACED_SIDE)?, None)
        };
        let page = doc.as_ref().map(PdfDoc::page);
        let picture = doc.as_ref().map_or_else(|| pic.id(), PdfDoc::picture_id);
        let m = self.session.model_mut();
        if !m.images.contains_key(&picture) {
            require(m.images.len() < openarchistudio_core::texture::MAX_IMAGES, "picture count")?;
            stored.budget.check()?;
            m.images.insert(picture.clone(), pic);
        }
        if let Some(doc) = doc {
            m.pdfs.entry(picture.clone()).or_insert(doc);
        }
        Ok(Asset { picture, page, bounds })
    }

    fn drawing_image(&mut self, stored: &mut Stored, id: Id, owner: Id) -> Result<PlacedImage> {
        let v = self.db.get(id);
        let position = views::DrawingPosition::read(v)?;
        require(position.angle()? == 0., "rotated drawing")?;
        let origin = views::drawing_origin(v);
        require(v.int(origin + 57)? == 5 && v.int(origin + 61)? == 0, "unsupported image frame")?;
        let scale = position.magnification()? * 1000.;
        let [x, y] = v.point(origin)?;
        let [l, b, r, t] = v.point(origin + 25)?;
        require(r > l && t > b && scale > 0., "drawing frame")?;
        let key = self.db.link(self.db.one(v, "stored-drawing")?, "drawing-data")?;
        if !stored.assets.contains_key(&key) {
            let asset = self.load_asset(stored, key)?;
            stored.assets.insert(key, asset);
        }
        let asset = &stored.assets[&key];
        let [x0, y0, x1, y1] = asset.bounds;
        let (w, h) = ((x1 - x0) * scale, (y1 - y0) * scale);
        require(
            w > 0. && w <= openarchistudio_core::model::MAX_IMAGE_WIDTH && h > 0. && h <= openarchistudio_core::model::MAX_IMAGE_WIDTH,
            "drawing extents",
        )?;
        let (at, crop) = if position.cropped()? {
            let (u, v) = (x + x0 * scale, y + y0 * scale);
            let crop = [(l - u) / w, (b - v) / h, (r - u) / w, (t - v) / h];
            (P2(u + w / 2., v + h / 2.), Some(crop))
        } else {
            require(((r - l) - w).abs() < 0.1 && ((t - b) - h).abs() < 0.1, "drawing bounds ratio")?;
            (P2((l + r) / 2., (b + t) / 2.), None)
        };
        let image = PlacedImage {
            external_only: false,
            manual_update: false,
            source_size: None,
            linked_image: None,
            angle: 0.,
            picture: asset.picture.clone(),
            level: native_guid(owner),
            at,
            width: w,
            crop,
            view: None,
            path: None,
            page: asset.page,
            front: false,
            flip_x: false,
            flip_y: false,
            snaps: false,
        };
        require(image.valid_crop(&self.session.model), "invalid drawing crop")?;
        if !image.height(&self.session.model).is_some_and(|a| (a - h).abs() < 0.1) {
            self.report.partial(id, "source drawing aspect");
        }
        Ok(image)
    }

    pub(super) fn stored_drawing(&mut self, stored: &mut Stored, owner: Id, master: Option<&str>, reference: Id) -> Result<bool> {
        let db = self.db;
        let id = db.link(db.get(reference), "drawing")?;
        if db.many(db.get(id), "stored-drawing").is_empty() {
            return Ok(false);
        }
        self.progress.check()?;
        let mut image = self.drawing_image(stored, id, owner)?;
        match source_path(db.get(reference), id, image.page.is_some()) {
            Ok(path) => image.path = Some(path),
            Err(_) => self.report.partial(id, "embedded source retained without live external link"),
        }
        if let Some(name) = master {
            self.session.model_mut().browser.masters.get_mut(name).ok_or("master")?.settings.pictures.push(image);
        } else {
            self.add_paper_element(id, Element::Image(image))?;
        }
        Ok(true)
    }
}
