//! Source files embedded inside a placed drawing's compressed display data.
//! Do not look up the external path or execute any display instructions.
use super::*;
use crate::{
    geom::P2,
    model::{Element, PlacedImage},
    pdf_in::PdfDoc,
    texture::{MAX_PLACED_SIDE, Picture},
};
use flate2::read::ZlibDecoder;
use std::io::Read;

struct Asset {
    picture: String,
    page: Option<u32>,
    // Original drawing coordinates in metres, relative to its origin.
    bounds: [f64; 4],
}

pub(super) struct Stored {
    assets: HashMap<Id, Asset>,
    budget: crate::memory::Budget,
    remaining: usize,
}

impl Stored {
    pub(super) fn new() -> Result<Self> {
        let budget = crate::memory::Budget::start(0, 1)?.unwrap_or_else(crate::memory::Budget::none);
        let remaining = budget.left().unwrap_or(1 << 30).min(usize::MAX as u64) as usize;
        Ok(Self { assets: HashMap::new(), budget, remaining })
    }

    fn inflate(&mut self, v: Data<'_>, progress: &Progress) -> Result<Vec<u8>> {
        let n = v.int(69)?;
        require(n <= 32, "drawing clip count")?;
        let mut i = 73;
        for _ in 0..n {
            let len = v.int(i + 2)?;
            v.bytes(i + 6, len)?;
            i += 6 + len;
        }
        let size = v.int(i)?.checked_sub(i - 47).ok_or("drawing size")?;
        require(size <= 128 << 20 && size <= self.remaining && v.byte(i + 8)? == 1, "drawing decompression budget or codec")?;
        self.remaining -= size;
        let mut stream = ZlibDecoder::new(v.bytes(i + 13, v.int(i + 9)?)?);
        let mut decoded = Vec::new();
        let mut page = [0u8; 65536];
        loop {
            self.budget.check()?;
            progress.check()?;
            let n = stream.read(&mut page).map_err(|e| format!("drawing compression {e}"))?;
            if n == 0 {
                break;
            }
            require(decoded.len() + n <= size, "drawing overflow")?;
            decoded.extend_from_slice(&page[..n]);
        }
        require(decoded.len() == size, "truncated drawing")?;
        Ok(decoded)
    }
}

// A length-prefixed source follows a variable style table. Check signatures,
// byte extents and its own local bounds before asking a codec to read it.
fn source(v: Data<'_>) -> Result<(&[u8], [f64; 4])> {
    let limit = v.0.len().min(1 << 20);
    for p in 44..limit {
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

impl Project<'_> {
    fn load_asset(&mut self, stored: &mut Stored, key: Id) -> Result<Asset> {
        let data = stored.inflate(self.db.get(key), self.progress)?;
        let (file, bounds) = source(Data(&data))?;
        let title = format!("PLN {}", native_guid(key));
        let (pic, doc) = if file.starts_with(b"%PDF-") {
            let (pic, _, count) = crate::pdf_in::page(&title, file.to_vec(), 1)?;
            require(count == 1, "multi-page drawing needs page selection")?;
            (pic, Some(PdfDoc::new(&title, file.to_vec(), 1)?))
        } else {
            (Picture::import_at(&title, file, MAX_PLACED_SIDE)?, None)
        };
        let page = doc.as_ref().map(|_| 1);
        let picture = pic.id();
        let m = self.session.model_mut();
        if !m.images.contains_key(&picture) {
            require(m.images.len() < crate::texture::MAX_IMAGES, "picture count")?;
            let (w, h) = pic.size();
            stored.remaining = stored.remaining.checked_sub(w * h * 4).ok_or("drawing pixel budget")?;
            m.images.insert(picture.clone(), pic);
        }
        if let Some(doc) = doc {
            m.pdfs.entry(picture.clone()).or_insert(doc);
        }
        Ok(Asset { picture, page, bounds })
    }

    fn drawing_image(&mut self, stored: &mut Stored, id: Id, owner: Id) -> Result<PlacedImage> {
        let v = self.db.get(id);
        require(v.number(440)? == 0., "rotated drawing")?;
        let scale = v.number(432)? * 1000.;
        let [x, y] = v.point(120)?;
        let [l, b, r, t] = v.point(145)?;
        require(r > l && t > b && scale > 0., "drawing frame")?;
        let key = self.db.link(self.db.one(v, "stored-drawing")?, "drawing-data")?;
        if !stored.assets.contains_key(&key) {
            let asset = self.load_asset(stored, key)?;
            stored.assets.insert(key, asset);
        }
        let asset = &stored.assets[&key];
        let [x0, y0, x1, y1] = asset.bounds;
        let (w, h) = ((x1 - x0) * scale, (y1 - y0) * scale);
        require(w > 0. && w <= crate::model::MAX_IMAGE_WIDTH && h > 0. && h <= crate::model::MAX_IMAGE_WIDTH, "drawing extents")?;
        let (at, crop) = if v.byte(461)? != 0 {
            let (u, v) = (x + x0 * scale, y + y0 * scale);
            let source = [(l - u) / w, (b - v) / h, (r - u) / w, (t - v) / h];
            let crop = source.map(|n| n.clamp(0., 1.));
            if source.iter().zip(crop).any(|(a, b)| (a - b).abs() > 1e-5) {
                self.report.partial(id, "blank margins outside source image omitted");
            }
            (P2(u + w / 2., v + h / 2.), Some(crop))
        } else {
            require(((r - l) - w).abs() < 0.1 && ((t - b) - h).abs() < 0.1, "drawing bounds ratio")?;
            (P2((l + r) / 2., (b + t) / 2.), None)
        };
        let image = PlacedImage {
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
        require(image.valid_crop(), "invalid drawing crop")?;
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
        let image = self.drawing_image(stored, id, owner)?;
        if let Some(name) = master {
            self.session.model_mut().browser.masters.get_mut(name).ok_or("master")?.settings.pictures.push(image);
        } else {
            self.add_paper_element(id, Element::Image(image))?;
        }
        self.report.partial(id, "embedded source retained without live external link");
        Ok(true)
    }
}
