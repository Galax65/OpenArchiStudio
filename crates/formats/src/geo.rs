//! Map tiles, OpenStreetMap requests and coordinates shared by the editor and importers.
pub use bimcraft_core::geo::{
    Bbox, DEFAULT_FETCH_RADIUS_M, Layers, MAX_FETCH_AREA_KM2, MAX_TILE_SIDE, MAX_TILES, MAX_ZOOM, Reply, Tile, overpass_query,
    parse_coordinates, tile_lonlat, tile_xy, tiles_for, utm_epsg, zone_of, zoom_for,
};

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
