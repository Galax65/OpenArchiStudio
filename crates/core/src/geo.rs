//! Where to fetch from, and what comes back: a bounding box on the Earth, the tiles of the Web Mercator map that cover it, the
//! Overpass query for its buildings, and the hook (`GeoSource`) an app attaches to do the fetching. All pure: the core never touches
//! the network, so `fetch_osm` asks the hook, and a build without one refuses it.
//! What an app's hook returns is hostile, as a file is: the commands check it.

use crate::geom::P2;
pub use openarchistudio_exchange::geo::*;
use std::sync::Arc;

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
