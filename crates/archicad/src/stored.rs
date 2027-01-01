//! Source files embedded inside a placed drawing's compressed display data.
//! Do not look up the external path or execute any display instructions.
use super::*;
use flate2::{Decompress, FlushDecompress, Status};
use openarchistudio_core::{
    geom::P2,
    model::{Element, PlacedImage},
    pdf_in::PdfDoc,
    texture::{MAX_PLACED_SIDE, Picture},
};
use std::borrow::Cow;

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

    fn payload<'a>(&mut self, v: Data<'a>, progress: &Progress) -> Result<Cow<'a, [u8]>> {
        let revision = v.short(42)?;
        if matches!(revision, 2 | 3) {
            // These records have no clip directory. Stay inside the first
            // sized field, excluding the following references and previews.
            require(v.byte(44)? == 1, "drawing data version")?;
            let record = Data(v.bytes(39, v.int(35)?)?);
            if revision == 2 {
                require(record.short(30)? == 0x204, "drawing data header")?;
                return Ok(Cow::Borrowed(record.bytes(30, 6 + record.int(32)?)?));
            }
            return self.inflate(record, 22, revision, progress).map(Cow::Owned);
        }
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
        self.inflate(v, i, revision, progress).map(Cow::Owned)
    }

    fn inflate(&mut self, v: Data<'_>, i: usize, revision: usize, progress: &Progress) -> Result<Vec<u8>> {
        let prefix = if revision == 3 { 0 } else { i - 47 };
        let size = v.int(i)?.checked_sub(prefix).ok_or("drawing size")?;
        require(v.byte(i + 8)? == 1, "unsupported drawing compression")?;
        let packed = v.bytes(i + 13, v.int(i + 9)?)?;
        // DEFLATE can encode at most 258 bytes per length/distance pair
        // (at least two bits). Do not allocate the declared size up front.
        let limit = packed.len().saturating_mul(1032);
        require(size <= limit, "impossible drawing expansion")?;
        // The older display list can extend beyond its nominal byte count.
        // Bound this variation to one page and check the complete zlib stream.
        // A sized 0x206 inner record instead adds exactly four bytes.
        let extra = match revision {
            3 => 65536,
            0x304 => 4,
            _ => 0,
        };
        let ceiling = size.saturating_add(extra).min(limit);
        let mut stream = Decompress::new(true);
        let mut decoded = Vec::new();
        let mut page = [0u8; 65536];
        loop {
            self.budget.check()?;
            progress.check()?;
            let before = stream.total_in() as usize;
            let status =
                stream.decompress(&packed[before..], &mut page, FlushDecompress::None).map_err(|e| format!("drawing compression {e}"))?;
            let n = stream.total_out() as usize - decoded.len();
            require(n <= ceiling.saturating_sub(decoded.len()), "drawing overflow")?;
            if decoded.capacity() - decoded.len() < n {
                let more = (ceiling - decoded.len()).min(decoded.len().max(page.len()));
                let more = more.min(self.budget.left().unwrap_or(u64::MAX).min(usize::MAX as u64) as usize);
                require(more >= n, "drawing memory budget")?;
                decoded.try_reserve_exact(more).map_err(|e| e.to_string())?;
            }
            decoded.extend_from_slice(&page[..n]);
            if status == Status::StreamEnd {
                break;
            }
            require(n != 0 || stream.total_in() as usize > before, "truncated drawing stream")?;
        }
        let body = Data(&decoded);
        match revision {
            3 => require(decoded.len() >= size && body.short(0)? == 5, "earlier drawing length")?,
            0x304 if decoded.len() != size => {
                require(decoded.len() == size + 4 && body.short(0)? == 0x206 && body.int(2)? + 6 == decoded.len(), "sized drawing length")?;
            }
            _ => require(decoded.len() == size, "truncated drawing")?,
        }
        Ok(decoded)
    }
}

#[test]
fn drawing_payload_respects_the_inner_length_and_record_boundary() {
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    let mut stored = Stored::new().unwrap();
    let progress = Progress::new();
    let compressed = |revision: u16, body: &[u8], size: u32| {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(body).unwrap();
        let packed = encoder.finish().unwrap();
        let mut bytes = vec![0; if revision == 3 { 61 } else { 73 }];
        bytes[42..44].copy_from_slice(&revision.to_le_bytes());
        if revision == 3 {
            bytes[44] = 1;
        }
        bytes.extend(size.to_le_bytes());
        bytes.extend([0, 0, 0, 0, 1]);
        bytes.extend((packed.len() as u32).to_le_bytes());
        bytes.extend(packed);
        let n = (bytes.len() - 39) as u32;
        bytes[35..39].copy_from_slice(&n.to_le_bytes());
        bytes
    };
    let mut note = [6, 2, 4, 0, 0, 0, 1, 2, 3, 4];
    let mut bytes = compressed(0x304, &note, 32);
    assert_eq!(stored.payload(Data(&bytes), &progress).unwrap().as_ref(), note);
    bytes.pop();
    assert!(stored.payload(Data(&bytes), &progress).is_err());
    note[2] = 5;
    assert!(stored.payload(Data(&compressed(0x304, &note, 32)), &progress).is_err());
    let legacy = [5, 0, 1, 2, 3, 4];
    let mut bytes = compressed(3, &legacy, 4);
    assert_eq!(stored.payload(Data(&bytes), &progress).unwrap().as_ref(), legacy);
    bytes[35] -= 1;
    assert!(stored.payload(Data(&bytes), &progress).is_err());
    let mut raw = vec![0; 69];
    raw[35] = 38;
    raw[42] = 2;
    raw[44] = 1;
    raw.extend([4, 2, 2, 0, 0, 0, 10, 11, 99]);
    assert_eq!(stored.payload(Data(&raw), &progress).unwrap().as_ref(), &raw[69..77]);
    raw[71] = 3;
    assert!(stored.payload(Data(&raw), &progress).is_err());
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
        let data = stored.payload(self.db.get(key), self.progress)?;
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
