//! Where to fetch from, and what comes back: a bounding box on the Earth, the tiles of the Web Mercator map that cover it, the
//! Overpass query for its buildings, and the hook (`GeoSource`) an app attaches to do the fetching. All pure: the core never touches
//! the network, so `fetch_osm` asks the hook, and a build without one refuses it.
//! What an app's hook returns is hostile, as a file is: the commands check it.

use crate::geom::P2;
pub use openarchistudio_exchange::geo::*;
use std::sync::Arc;

/// The half-width of the box a fetch takes round the project's origin when it is given none, metres.
pub const DEFAULT_FETCH_RADIUS_M: f64 = 1000.0;

/// The most map tiles one fetch may need.
pub const MAX_TILES: usize = 100;

/// The finest Web Mercator zoom the map is drawn at.
pub const MAX_ZOOM: u8 = 15;

/// The Web Mercator map ends at this latitude.
const MAX_MERCATOR_LAT: f64 = 85.051_128_779_8;

/// The metres a pixel is across at the equator at zoom 0, on 256 px tiles.
const EQUATOR_METRES_PER_PIXEL: f64 = 156_543.033_92;

/// A place's position on the Web Mercator map at `zoom`, in tiles: whole numbers are tile corners.
pub fn tile_xy(lon: f64, lat: f64, zoom: u8) -> (f64, f64) {
    let n = 2f64.powi(i32::from(zoom));
    let lat = lat.clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT).to_radians();
    ((lon + 180.0) / 360.0 * n, (1.0 - lat.tan().asinh() / std::f64::consts::PI) / 2.0 * n)
}

/// The longitude and latitude of a position on the map at `zoom`, in tiles.
pub fn tile_lonlat(x: f64, y: f64, zoom: u8) -> (f64, f64) {
    let n = 2f64.powi(i32::from(zoom));
    (x / n * 360.0 - 180.0, (std::f64::consts::PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees())
}

/// The tiles (x, y) at `zoom` that cover the box, row after row from the north, or why there are too many.
pub fn tiles_for(b: &Bbox, zoom: u8) -> Result<Vec<(u32, u32)>, String> {
    let last = 2f64.powi(i32::from(zoom)) - 1.0;
    let cell = |v: f64| v.floor().clamp(0.0, last) as u32;
    let ((x0, y0), (x1, y1)) = (tile_xy(b.west, b.north, zoom), tile_xy(b.east, b.south, zoom));
    let (x0, y0, x1, y1) = (cell(x0), cell(y0), cell(x1), cell(y1));
    let count = u64::from(x1 - x0 + 1) * u64::from(y1 - y0 + 1);
    if count > MAX_TILES as u64 {
        return Err(format!(
            "the box needs {count} map tiles at zoom {zoom}; at most {MAX_TILES}: use a smaller box or a larger `spacing`"
        ));
    }
    Ok((y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y))).collect())
}

/// The coarsest zoom whose ground resolution at the box is `metres_per_pixel` or finer, up to [`MAX_ZOOM`].
pub fn zoom_for(b: &Bbox, metres_per_pixel: f64) -> u8 {
    if !metres_per_pixel.is_finite() || metres_per_pixel <= 0.0 {
        return MAX_ZOOM;
    }
    let cos = b.centre().1.to_radians().cos().max(1e-3);
    let z = (EQUATOR_METRES_PER_PIXEL * cos / metres_per_pixel).log2().ceil();
    z.clamp(0.0, f64::from(MAX_ZOOM)) as u8
}

/// What to ask Overpass for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layers {
    /// Parts of buildings too (and the columns that hold them up): a building is its parts, so by default.
    pub parts: bool,
    /// The entrances, doors and exits mapped as nodes.
    pub entrances: bool,
}

impl Default for Layers {
    fn default() -> Layers {
        Layers { parts: true, entrances: true }
    }
}

/// A degree as the query writes it: seven places at most, no trailing zeros, no exponent.
fn degrees(x: f64) -> String {
    let text = format!("{x:.7}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" || text.is_empty() { "0".into() } else { text.into() }
}

/// The Overpass QL that asks for the buildings in the box, with their geometry.
pub fn overpass_query(b: &Bbox, layers: Layers) -> String {
    let at = format!("({},{},{},{})", degrees(b.south), degrees(b.west), degrees(b.north), degrees(b.east));
    let mut q =
        format!("[out:json][timeout:60][maxsize:67108864];(way[\"building\"]{at};relation[\"building\"][\"type\"=\"multipolygon\"]{at};");
    if layers.parts {
        q.push_str(&format!(
            "way[\"building:part\"]{at};relation[\"building:part\"][\"type\"=\"multipolygon\"]{at};relation[\"type\"=\"building\"]{at};way[\"man_made\"=\"column\"]{at};"
        ));
    }
    if layers.entrances {
        q.push_str(&format!("node[\"entrance\"]{at};node[\"door\"]{at};"));
    }
    q.push_str(");out geom;");
    q
}

/// What an Overpass fetch brings.
#[derive(Clone, Debug)]
pub struct Reply {
    pub text: String,
    /// It was kept from an earlier fetch.
    pub cached: bool,
}

/// A tile of the map as a picture: `side` x `side` pixels of RGBA, row after row from the top left.
#[derive(Clone, Debug)]
pub struct Tile {
    pub rgba: Vec<u8>,
    pub side: u32,
    /// It was kept from an earlier fetch.
    pub cached: bool,
}

/// The most a tile may be across, pixels: the map's own are 256.
pub const MAX_TILE_SIDE: u32 = 512;

impl Tile {
    /// Whether it is a picture of the size it says (what an app's hook returns is hostile, as a file is).
    pub fn check(&self) -> Result<(), String> {
        let side = self.side as usize;
        if self.side == 0 || self.side > MAX_TILE_SIDE || self.rgba.len() != side * side * 4 {
            return Err(format!(
                "a map tile is up to {MAX_TILE_SIDE} pixels across, in RGBA, not {} bytes for {} pixels across",
                self.rgba.len(),
                self.side
            ));
        }
        Ok(())
    }
}

/// What fetches for the core: an app attaches one (the desktop's, which talks to the network); a headless build has none.
pub trait GeoSource: Send + Sync {
    /// The Overpass reply to `query` for `bbox`.
    fn overpass(&self, bbox: &Bbox, query: &str) -> Result<Reply, String>;
    /// The credit that goes with the data: `osm`; `tiles` is the map's.
    fn attribution(&self, what: &str) -> String;
    /// The picture of the map tile at `zoom`, column `x`, row `y`: what the map a place is picked on is drawn with. A fetcher with
    /// none says so.
    fn tile(&self, _zoom: u8, _x: u32, _y: u32) -> Result<Tile, String> {
        Err("this OpenArchiStudio has no map tiles: give the place as latitude and longitude".into())
    }
}

/// A fetcher an app attached.
pub type Fetcher = Arc<dyn GeoSource>;

/// What an app fetched on a thread of its own, held so the command `fetch_osm` can be run on the main thread over it: it asks this
/// for the same box and query, and is answered at once, from memory. One validation path, one undo
/// step and one report, and the window never waits on the network. Anything else is refused, never fetched; the credits are the real
/// source's.
pub struct Prefetched {
    inner: Fetcher,
    bbox: Bbox,
    osm: Option<(String, Reply)>,
}

impl Prefetched {
    /// Nothing held yet, for `bbox`; `inner` names the credits.
    pub fn new(inner: Fetcher, bbox: Bbox) -> Prefetched {
        Prefetched { inner, bbox, osm: None }
    }

    /// Holds the Overpass `reply` to `query`.
    pub fn with_osm(mut self, query: String, reply: Reply) -> Prefetched {
        self.osm = Some((query, reply));
        self
    }
}

impl GeoSource for Prefetched {
    fn overpass(&self, bbox: &Bbox, query: &str) -> Result<Reply, String> {
        match &self.osm {
            Some((q, reply)) if *bbox == self.bbox && q == query => Ok(reply.clone()),
            _ => Err("this is not what was fetched: ask again from the Site tab".into()),
        }
    }

    fn attribution(&self, what: &str) -> String {
        self.inner.attribution(what)
    }

    fn tile(&self, zoom: u8, x: u32, y: u32) -> Result<Tile, String> {
        self.inner.tile(zoom, x, y)
    }
}

/// The standard UTM zone of a place, with Norway's and Svalbard's exceptions.
pub fn zone_of(longitude: f64, latitude: f64) -> u8 {
    if !longitude.is_finite() || !latitude.is_finite() {
        return 31;
    }
    let mut zone = (((longitude + 180.0) / 6.0).floor() as i64 + 1).clamp(1, 60) as u8;
    if (56.0..64.0).contains(&latitude) && (3.0..12.0).contains(&longitude) {
        zone = 32;
    }
    if (72.0..84.0).contains(&latitude) {
        zone = match longitude {
            l if (0.0..9.0).contains(&l) => 31,
            l if (9.0..21.0).contains(&l) => 33,
            l if (21.0..33.0).contains(&l) => 35,
            l if (33.0..42.0).contains(&l) => 37,
            _ => zone,
        };
    }
    zone
}

/// The EPSG code of WGS 84 / UTM for a place: 326zz north of the equator, 327zz south.
pub fn utm_epsg(longitude: f64, latitude: f64) -> u32 {
    (if latitude >= 0.0 { 32600 } else { 32700 }) + u32::from(zone_of(longitude, latitude))
}

/// The longest text [`parse_coordinates`] reads: a pair is under fifty characters, and a clipboard holds anything.
const MAX_COORDINATES: usize = 200;

/// One number of a pair, with the hemisphere it names (`N`, `S`, `E` or `W`, before or after it), as the sign it makes: `23.5505 S` is
/// -23.5505. A decimal comma is a point; a degree sign is dropped.
fn coordinate(part: &str) -> Result<(f64, Option<char>), String> {
    let text = part.trim().replace('°', "");
    let text = text.trim();
    let number = |t: &str| -> Option<f64> {
        let t = t.trim();
        let t = if t.contains('.') { t.to_string() } else { t.replace(',', ".") };
        t.parse::<f64>().ok().filter(|x| x.is_finite())
    };
    if let Some(x) = number(text) {
        return Ok((x, None));
    }
    let hemisphere = |c: char| matches!(c.to_ascii_uppercase(), 'N' | 'S' | 'E' | 'W');
    let (first, last) = (text.chars().next(), text.chars().next_back());
    let tries = [
        first.filter(|c| hemisphere(*c)).map(|c| (c, &text[c.len_utf8()..])),
        last.filter(|c| hemisphere(*c)).map(|c| (c, &text[..text.len() - c.len_utf8()])),
    ];
    for (letter, rest) in tries.into_iter().flatten() {
        if let Some(x) = number(rest) {
            let letter = letter.to_ascii_uppercase();
            if x < 0.0 || rest.trim_start().starts_with('+') {
                return Err(format!("`{text}` has a sign and a hemisphere ({letter}): give one or the other"));
            }
            return Ok((if matches!(letter, 'S' | 'W') { -x } else { x }, Some(letter)));
        }
    }
    Err(format!("`{text}` is not a number of degrees"))
}

/// A latitude and a longitude, degrees, read from the text of a pair as a map gives it: `51.2254809, 6.7700762`, with a `;` or a space
/// for the comma, a decimal comma (`51,2254809; 6,7700762`), degree signs, brackets, and `N`, `S`, `E`, `W` before or after a number
/// (which may then come in either order). The pair is latitude first unless a hemisphere says otherwise; a latitude beyond 90 or a
/// longitude beyond 180 is refused, never taken for a swapped pair.
pub fn parse_coordinates(text: &str) -> Result<(f64, f64), String> {
    let wanted = "give a latitude and longitude in degrees, such as 51.2254809, 6.7700762";
    let t = text.trim();
    if t.is_empty() {
        return Err(wanted.to_string());
    }
    if t.chars().count() > MAX_COORDINATES {
        return Err(format!("that is too long to be a pair of coordinates: {wanted}"));
    }
    let t = t.trim_matches(|c| "()[]{}".contains(c)).trim();
    let parts: Vec<&str> = if t.contains(';') {
        t.split(';').collect()
    } else if t.matches(',').count() == 1 {
        t.split(',').collect()
    } else {
        t.split_whitespace().collect()
    };
    let [first, second] = parts.as_slice() else {
        return Err(format!("two numbers (latitude, longitude) are wanted, not {}: {wanted}", parts.len()));
    };
    let ((a, ha), (b, hb)) = (coordinate(first)?, coordinate(second)?);
    let is_latitude = |h: char| matches!(h, 'N' | 'S');
    // Which is the latitude: what a hemisphere says, else the first.
    let first_is_latitude = match (ha, hb) {
        (Some(x), Some(y)) if is_latitude(x) == is_latitude(y) => {
            return Err(format!(
                "`{first}` and `{second}` are both a {}: one latitude (N, S) and one longitude (E, W) are wanted",
                if is_latitude(x) { "latitude" } else { "longitude" }
            ));
        }
        (Some(x), _) => is_latitude(x),
        (None, Some(y)) => !is_latitude(y),
        (None, None) => true,
    };
    let (latitude, longitude) = if first_is_latitude { (a, b) } else { (b, a) };
    if latitude.abs() > 90.0 {
        return Err(format!("the latitude {latitude} is beyond 90°: a pair is latitude first, then longitude"));
    }
    if longitude.abs() > 180.0 {
        return Err(format!("the longitude {longitude} is beyond 180°"));
    }
    Ok((latitude, longitude))
}

/// The active site's way between WGS84 and the project's own coordinates, built once for the many points of an import or a
/// fetch: its georeference (`Model::site`) and its map system's projector.
pub struct Projector {
    site: crate::model::Georeference,
    map: crate::crs::Projector,
}

impl Projector {
    /// The projector of `m`'s active site; refused, saying how to give it one, when the site has no map system.
    pub fn of(m: &crate::model::Model) -> Result<Projector, String> {
        let site = m.site().clone();
        let code = crate::crs::code(&site.crs).ok_or_else(|| {
            let name = serde_json::Value::from(m.coordinates.active.as_str());
            format!(
                "the project has no place on Earth: give its site a map system and where it is, as `location {{\"name\": {name}, \
                 \"crs\": \"EPSG:32723\", \"latitude\": -23.5505, \"longitude\": -46.6333}}` (Manage > Location); WGS 84's UTM \
                 zone of the place (EPSG:326zz north of the equator, 327zz south) suits most places"
            )
        })?;
        Ok(Projector { map: crate::crs::Projector::new(code)?, site })
    }

    /// Longitude `lon`, latitude `lat` as a point of the project's plan, mm.
    pub fn point(&self, lon: f64, lat: f64) -> Result<P2, String> {
        let (e, n) = self.map.from_wgs84(lon, lat)?;
        let [x, y, _] = self.site.to_internal([e, n, self.site.height]);
        let p = P2(x, y);
        if !(x.is_finite() && y.is_finite()) || x.abs() > crate::model::MAX_COORD || y.abs() > crate::model::MAX_COORD {
            return Err(format!("{lon}, {lat} is too far from the project's origin to be drawn in it"));
        }
        Ok(p)
    }

    /// Point `q` of the project's plan (mm) as longitude and latitude.
    pub fn lonlat(&self, q: P2) -> Result<(f64, f64), String> {
        let [e, n, _] = self.site.to_shared([q.0, q.1, 0.0]);
        self.map.to_wgs84(e, n)
    }

    /// Where the project's internal origin is on Earth.
    pub fn origin(&self) -> Result<(f64, f64), String> {
        self.lonlat(P2(0.0, 0.0))
    }

    /// The height on the map of the project's zero, mm (what a height above sea level is less to be one of the project's).
    pub fn height(&self) -> f64 {
        self.site.height
    }

    /// The site it projects through.
    pub fn site(&self) -> &crate::model::Georeference {
        &self.site
    }
}
