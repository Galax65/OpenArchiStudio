//! What `geo` has for the crates below `openarchistudio-core`, which holds the rest of it.

/// The most area one fetch may cover, km².
pub const MAX_FETCH_AREA_KM2: f64 = 25.0;

/// Earth's mean radius, km.
const RADIUS_KM: f64 = 6371.0088;

/// Metres in a degree of latitude, near enough.
const METRES_PER_DEGREE: f64 = 111_320.0;

/// A box on the Earth: south and north latitude, west and east longitude, degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bbox {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

impl Bbox {
    /// The box, in Overpass's order (south, west, north, east), or what is wrong with it.
    pub fn new(south: f64, west: f64, north: f64, east: f64) -> Result<Bbox, String> {
        let ok = [south, west, north, east].iter().all(|x| x.is_finite())
            && -90.0 <= south
            && south < north
            && north <= 90.0
            && -180.0 <= west
            && west < east
            && east <= 180.0;
        if ok {
            Ok(Bbox { south, west, north, east })
        } else {
            Err(format!(
                "`bbox` is [south, west, north, east] in degrees, south below north and west below east, not [{south}, {west}, {north}, {east}]"
            ))
        }
    }

    pub fn as_array(&self) -> [f64; 4] {
        [self.south, self.west, self.north, self.east]
    }

    pub fn contains(&self, lon: f64, lat: f64) -> bool {
        (self.west..=self.east).contains(&lon) && (self.south..=self.north).contains(&lat)
    }

    /// The middle, as (longitude, latitude).
    pub fn centre(&self) -> (f64, f64) {
        ((self.west + self.east) / 2.0, (self.south + self.north) / 2.0)
    }

    /// Its area on a sphere, km².
    pub fn area_km2(&self) -> f64 {
        RADIUS_KM * RADIUS_KM * (self.east - self.west).to_radians() * (self.north.to_radians().sin() - self.south.to_radians().sin())
    }

    /// The box `radius` metres each way round a place.
    pub fn around(lon: f64, lat: f64, radius: f64) -> Result<Bbox, String> {
        if !radius.is_finite() || radius <= 0.0 || radius > 1e6 {
            return Err(format!("`radius` is a distance in metres above 0 and up to 1,000,000, not {radius}"));
        }
        let (dlat, cos) = (radius / METRES_PER_DEGREE, lat.to_radians().cos());
        if !lon.is_finite() || !lat.is_finite() || cos < 1e-6 {
            return Err(format!("a box cannot be put round ({lon}, {lat})"));
        }
        let dlon = radius / (METRES_PER_DEGREE * cos);
        Bbox::new(lat - dlat, lon - dlon, lat + dlat, lon + dlon)
            .map_err(|_| format!("a box of {radius} m round ({lon}, {lat}) runs off the map: use a smaller `radius`"))
    }

    /// Whether it is small enough to fetch.
    pub fn check_area(&self) -> Result<(), String> {
        let area = self.area_km2();
        if area <= MAX_FETCH_AREA_KM2 {
            Ok(())
        } else {
            Err(format!(
                "the box is {area:.1} km², more than the {MAX_FETCH_AREA_KM2} km² one fetch may cover: use a smaller `bbox` or `radius`"
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAO_PAULO: (f64, f64) = (-46.6333, -23.5505);

    fn near(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    fn block() -> Bbox {
        Bbox::new(-23.56, -46.64, -23.54, -46.62).unwrap()
    }

    #[test]
    fn a_box_is_checked_and_has_its_area() {
        let b = block();
        assert_eq!(b.as_array(), [-23.56, -46.64, -23.54, -46.62]);
        // Independent: R^2 * dlon * (sin north - sin south) on a sphere of 6371.0088 km.
        assert!(near(b.area_km2(), 4.533_816, 1e-4), "{}", b.area_km2());
        assert!(near(Bbox::new(0.0, 0.0, 1.0, 1.0).unwrap().area_km2(), 12_363.718, 1e-2));
        assert!(b.contains(SAO_PAULO.0, SAO_PAULO.1) && !b.contains(-46.0, -23.55) && !b.contains(-46.63, -22.0));
        let (lon, lat) = b.centre();
        assert!(near(lon, -46.63, 1e-9) && near(lat, -23.55, 1e-9));
        for (s, w, n, e) in [
            (-23.5, -46.6, -23.6, -46.5),
            (-23.6, -46.5, -23.5, -46.6),
            (-23.6, -46.6, -23.6, -46.5),
            (-91.0, 0.0, 0.0, 1.0),
            (0.0, 0.0, 91.0, 1.0),
            (0.0, -181.0, 1.0, 0.0),
            (0.0, 0.0, 1.0, 181.0),
            (f64::NAN, 0.0, 1.0, 1.0),
            (0.0, 0.0, f64::INFINITY, 1.0),
        ] {
            assert!(Bbox::new(s, w, n, e).unwrap_err().contains("bbox"), "{s} {w} {n} {e}");
        }
    }

    #[test]
    fn a_box_round_a_place_is_the_size_asked_for_and_too_big_a_box_is_refused() {
        let b = Bbox::around(SAO_PAULO.0, SAO_PAULO.1, 1000.0).unwrap();
        assert!(near(b.area_km2(), 4.0, 0.05), "2 km by 2 km: {}", b.area_km2());
        assert!(b.contains(SAO_PAULO.0, SAO_PAULO.1));
        assert!(b.check_area().is_ok());
        let big = Bbox::around(SAO_PAULO.0, SAO_PAULO.1, 4000.0).unwrap();
        let why = big.check_area().unwrap_err();
        assert!(why.contains("km²") && why.contains("25"), "{why}");
        assert!(Bbox::around(0.0, 89.99999, 1000.0).is_err(), "over the pole");
        assert!(Bbox::around(179.9999, 0.0, 1000.0).is_err(), "over the antimeridian");
        assert!(Bbox::around(0.0, 0.0, -5.0).is_err() && Bbox::around(0.0, 0.0, f64::NAN).is_err() && Bbox::around(0.0, 0.0, 0.0).is_err());
    }
}
