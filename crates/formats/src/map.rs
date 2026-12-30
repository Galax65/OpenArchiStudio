//! Web Mercator placement, zoom and tile selection for the site map.
pub use bimcraft_core::map::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::Bbox;

    const MAX_LAT: f64 = 85.051_128_779_8;

    const SIZE: (f64, f64) = (800.0, 600.0);

    const HOME: (f64, f64) = (-46.6333, -23.5505);

    fn near(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn the_middle_of_the_view_is_its_place_and_a_pixel_goes_there_and_back() {
        let v = MapView::new(HOME.0, HOME.1, 12.0);
        let (x, y) = v.to_screen(HOME.0, HOME.1, SIZE);
        assert!(near(x, 400.0, 1e-9) && near(y, 300.0, 1e-9), "{x} {y}");
        for p in [(0.0, 0.0), (799.0, 599.0), (123.4, 456.7), (400.0, 300.0)] {
            let (lon, lat) = v.from_screen(p, SIZE);
            let q = v.to_screen(lon, lat, SIZE);
            assert!(near(q.0, p.0, 1e-6) && near(q.1, p.1, 1e-6), "{p:?} -> {q:?}");
        }
        // At zoom 12 a pixel is 156543.03392 * cos(lat) / 2^12 metres across: 100 pixels east is that far.
        let (lon, _) = v.from_screen((500.0, 300.0), SIZE);
        let metres = (lon - HOME.0) * 111_319.49 * HOME.1.to_radians().cos();
        let want = 156_543.033_92 * HOME.1.to_radians().cos() / 4096.0 * 100.0;
        assert!(near(metres, want, want * 0.002), "{metres} {want}");
    }

    #[test]
    fn a_drag_moves_the_map_under_the_pointer_and_a_wheel_zooms_about_it() {
        let mut v = MapView::new(HOME.0, HOME.1, 14.0);
        let under = v.from_screen((250.0, 200.0), SIZE);
        v.pan(37.0, -21.0);
        let moved = v.to_screen(under.0, under.1, SIZE);
        assert!(near(moved.0, 287.0, 1e-6) && near(moved.1, 179.0, 1e-6), "{moved:?}");
        // The place under the cursor stays there as the zoom changes, in and out.
        for by in [1.0, 0.37, -2.5, 3.0] {
            let p = (610.0, 140.0);
            let before = v.from_screen(p, SIZE);
            v.zoom_at(p, SIZE, by);
            let after = v.to_screen(before.0, before.1, SIZE);
            assert!(near(after.0, p.0, 1e-6) && near(after.1, p.1, 1e-6), "{by}: {after:?}");
        }
    }

    #[test]
    fn the_view_stays_on_the_map() {
        let v = MapView::new(190.0, 95.0, 30.0);
        assert!(near(v.lon, -170.0, 1e-9) && near(v.lat, MAX_LAT, 1e-9) && v.zoom == MAX_ZOOM, "{v:?}");
        let v = MapView::new(f64::NAN, f64::INFINITY, f64::NAN);
        assert_eq!((v.lon, v.zoom), (0.0, MIN_ZOOM));
        let mut v = MapView::new(179.9, 0.0, 5.0);
        v.pan(-50_000.0, 0.0);
        assert!((-180.0..180.0).contains(&v.lon), "{}", v.lon);
        let mut v = MapView::new(0.0, 80.0, 3.0);
        v.pan(0.0, 1e9);
        assert!(v.lat.is_finite() && v.lat.abs() <= MAX_LAT);
        let mut v = MapView::new(0.0, 0.0, 5.0);
        v.zoom_at((1.0, 1.0), SIZE, f64::NAN);
        v.zoom_at((1.0, 1.0), SIZE, -100.0);
        assert_eq!(v.zoom, MIN_ZOOM);
    }

    #[test]
    fn the_map_goes_round_the_date_line_and_ends_at_the_poles() {
        let v = MapView::new(179.9, 0.0, 4.0);
        let tiles = v.visible(SIZE);
        // Columns past the east edge are the west columns, drawn east of it.
        assert!(
            tiles.iter().any(|t| t.key.x == 0) && tiles.iter().any(|t| t.key.x == 15),
            "{:?}",
            tiles.iter().map(|t| t.key.x).collect::<Vec<_>>()
        );
        assert!(tiles.iter().all(|t| t.key.x < 16 && t.key.y < 16));
        let (x_east, _) = v.to_screen(-179.9, 0.0, SIZE);
        assert!(x_east > 400.0 && x_east < 420.0, "{x_east}");
        // No tile above or below the map.
        let v = MapView::new(0.0, 85.0, 2.0);
        assert!(v.visible(SIZE).iter().all(|t| t.key.y < 4));
    }

    #[test]
    fn a_view_asks_for_a_bounded_number_of_tiles_whatever_the_window() {
        let v = MapView::new(0.0, 0.0, 19.0);
        for size in [(1e9, 1e9), (0.0, 600.0), (f64::NAN, 1.0), (-5.0, -5.0), (16_000.0, 16_000.0)] {
            assert!(v.visible(size).len() <= MAX_VISIBLE, "{size:?}");
        }
        assert!(v.visible((0.0, 600.0)).is_empty() && v.visible((f64::NAN, 1.0)).is_empty());
    }

    #[test]
    fn fit_shows_a_box_whole_and_a_drag_makes_a_box() {
        let b = Bbox::new(-23.56, -46.64, -23.54, -46.62).unwrap();
        let v = MapView::fit(&b, SIZE);
        let ((x0, y0), (x1, y1)) = (v.to_screen(b.west, b.north, SIZE), v.to_screen(b.east, b.south, SIZE));
        assert!(x0 > 0.0 && y0 > 0.0 && x1 < 800.0 && y1 < 600.0, "{x0} {y0} {x1} {y1}");
        assert!((x1 - x0) > 300.0 || (y1 - y0) > 240.0, "it fills most of the view: {} x {}", x1 - x0, y1 - y0);
        // Dragged from any corner to any other, the box is the same.
        let (a, c) = ((x0, y0), (x1, y1));
        let first = v.box_between(a, c, SIZE).unwrap();
        for (p, q) in [((x1, y1), (x0, y0)), ((x0, y1), (x1, y0)), ((x1, y0), (x0, y1))] {
            let again = v.box_between(p, q, SIZE).unwrap();
            assert!(near(again.south, first.south, 1e-9) && near(again.east, first.east, 1e-9));
        }
        assert!(near(first.west, b.west, 1e-6) && near(first.north, b.north, 1e-6), "{first:?}");
        // A drag that goes nowhere is no box.
        assert!(v.box_between((100.0, 100.0), (100.0, 100.0), SIZE).is_err());
        assert!(v.box_between((100.0, 100.0), (100.0, 300.0), SIZE).is_err());
        // A fit of a world-sized box is a view that stays on the map.
        let world = Bbox::new(-80.0, -179.0, 80.0, 179.0).unwrap();
        let all = MapView::fit(&world, SIZE);
        assert!((MIN_ZOOM..=MAX_ZOOM).contains(&all.zoom) && all.zoom < 2.0, "{}", all.zoom);
        // A box of no size is a view at the finest zoom, not a number that is not one.
        let point = Bbox::new(10.0, 10.0, 10.000_000_1, 10.000_000_1).unwrap();
        assert_eq!(MapView::fit(&point, SIZE).zoom, MAX_ZOOM);
    }

    #[test]
    fn the_area_of_a_drawn_box_is_said_against_the_cap() {
        let small = Bbox::new(-23.56, -46.64, -23.54, -46.62).unwrap();
        assert!(box_note(&small).1);
        assert!(near(box_note(&small).0, 4.53, 0.01));
        let big = Bbox::new(-23.6, -46.7, -23.5, -46.6).unwrap();
        assert!(!box_note(&big).1);
    }

    #[test]
    fn the_graticule_has_a_few_round_lines() {
        let v = MapView::new(HOME.0, HOME.1, 12.0);
        let (lons, lats) = v.graticule(SIZE);
        assert!((2..=8).contains(&lons.len()) && (2..=8).contains(&lats.len()), "{lons:?} {lats:?}");
        for x in lons.iter().chain(&lats) {
            let step = (x * 1e4).round() / 1e4;
            assert!(near(*x, step, 1e-9), "{x} is not a round number of degrees");
        }
        // Zoomed right out: whole degrees, and no more lines than fit.
        let (lons, lats) = MapView::new(0.0, 0.0, 1.0).graticule(SIZE);
        assert!(lons.len() <= 12 && lats.len() <= 12);
    }
}
