use openarchistudio_core::geo::*;

const SAO_PAULO: (f64, f64) = (-46.6333, -23.5505);

fn near(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() <= eps
}

fn block() -> Bbox {
    Bbox::new(-23.56, -46.64, -23.54, -46.62).unwrap()
}

#[test]
fn places_have_tile_positions_as_the_web_mercator_map_has_them() {
    // Independent values (Python, the slippy map formulae) for São Paulo.
    for (z, x, y) in [
        (0, 0.370_463_055_555_555_6, 0.567_341_942_171_303_8),
        (1, 0.740_926_111_111_111_2, 1.134_683_884_342_607_7),
        (10, 379.354_168_888_888_9, 580.958_148_783_415_1),
        (14, 6_069.666_702_222_223, 9_295.330_380_534_642),
        (15, 12_139.333_404_444_445, 18_590.660_761_069_284),
    ] {
        let (tx, ty) = tile_xy(SAO_PAULO.0, SAO_PAULO.1, z);
        assert!(near(tx, x, 1e-9) && near(ty, y, 1e-9), "z{z}: {tx} {ty}");
        let (lon, lat) = tile_lonlat(tx, ty, z);
        assert!(near(lon, SAO_PAULO.0, 1e-9) && near(lat, SAO_PAULO.1, 1e-9), "z{z} back: {lon} {lat}");
    }
    assert_eq!(tile_xy(0.0, 0.0, 3), (4.0, 4.0));
    assert!(near(tile_xy(-180.0, 90.0, 2).1, 0.0, 1e-6), "past the map's top is its top");
    assert!(near(tile_xy(180.0, -90.0, 2).1, 4.0, 1e-6));
}

#[test]
fn the_tiles_that_cover_a_box_are_listed_and_too_many_are_refused() {
    let b = block();
    assert_eq!(tiles_for(&b, 12).unwrap(), [(1517, 2323)]);
    assert_eq!(tiles_for(&b, 14).unwrap(), [(6069, 9294), (6070, 9294), (6069, 9295), (6070, 9295)]);
    assert_eq!(tiles_for(&b, 15).unwrap().len(), 9);
    let wide = Bbox::new(-24.0, -47.0, -23.0, -46.0).unwrap();
    assert!(tiles_for(&wide, 15).unwrap_err().contains("tiles"));
}

#[test]
fn the_zoom_is_the_coarsest_that_is_fine_enough() {
    let b = block();
    // 156543.03392 * cos(lat) / 2^z metres a pixel: 17.5 at 13, 8.76 at 14, 4.38 at 15.
    assert_eq!(zoom_for(&b, 10.0), 14);
    assert_eq!(zoom_for(&b, 5.0), 15);
    assert_eq!(zoom_for(&b, 1.0), 15, "no finer than the tiles go");
    assert_eq!(zoom_for(&b, 1000.0), 8);
    assert_eq!(zoom_for(&b, 1e9), 0);
    assert_eq!(zoom_for(&b, f64::NAN), 15, "nonsense asks for the finest");
}

#[test]
fn the_overpass_query_asks_for_buildings_in_the_box() {
    // Without parts, the outlines alone (an agent may ask for that).
    let q = overpass_query(&block(), Layers { parts: false, entrances: false });
    assert_eq!(
        q,
        "[out:json][timeout:60][maxsize:67108864];(way[\"building\"](-23.56,-46.64,-23.54,-46.62);\
             relation[\"building\"][\"type\"=\"multipolygon\"](-23.56,-46.64,-23.54,-46.62););out geom;"
    );
    // By default a building is its parts: they, and the columns that hold a roof up, are in the query.
    assert_eq!(overpass_query(&block(), Layers::default()), overpass_query(&block(), Layers::default()));
    let with = overpass_query(&block(), Layers::default());
    assert!(with.contains("way[\"man_made\"=\"column\"](-23.56,-46.64,-23.54,-46.62)"), "{with}");
    assert!(with.contains("way[\"building:part\"](-23.56,-46.64,-23.54,-46.62)"), "{with}");
    assert!(with.contains("relation[\"building:part\"][\"type\"=\"multipolygon\"]"), "{with}");
    // A relation that groups an outline with its parts, too.
    assert!(with.contains("relation[\"type\"=\"building\"](-23.56,-46.64,-23.54,-46.62)"), "{with}");
    assert!(!overpass_query(&block(), Layers { parts: false, entrances: false }).contains("type\"=\"building"));
    // The entrances, doors and exits mapped as nodes, in the box; and not unless asked for.
    assert!(
        with.contains("node[\"entrance\"](-23.56,-46.64,-23.54,-46.62);node[\"door\"](-23.56,-46.64,-23.54,-46.62););out geom;"),
        "{with}"
    );
    assert!(!overpass_query(&block(), Layers { parts: true, entrances: false }).contains("node["));
    // Numbers are written plainly: no exponent, no trailing zeros.
    let tiny = Bbox::new(0.000_001, 0.5, 0.000_002, 1.0).unwrap();
    assert!(overpass_query(&tiny, Layers::default()).contains("(0.000001,0.5,0.000002,1)"), "{}", overpass_query(&tiny, Layers::default()));
}
