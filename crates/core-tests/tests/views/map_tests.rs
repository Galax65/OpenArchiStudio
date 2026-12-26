use openarchistudio_core::geo::tile_xy;
use openarchistudio_core::map::*;

const SIZE: (f64, f64) = (800.0, 600.0);

const HOME: (f64, f64) = (-46.6333, -23.5505);

fn near(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() <= eps
}

#[test]
fn the_tiles_cover_the_view_and_the_one_at_the_middle_is_the_place_s() {
    let v = MapView::new(HOME.0, HOME.1, 12.0);
    let tiles = v.visible(SIZE);
    assert!((12..=20).contains(&tiles.len()), "{}", tiles.len());
    // The nearest the middle is the tile the place is in (tile_xy is the independent reckoning).
    let (tx, ty) = tile_xy(HOME.0, HOME.1, 12);
    assert_eq!((tiles[0].key.x, tiles[0].key.y), (tx.floor() as u32, ty.floor() as u32));
    // Between them they cover every pixel: the corners and the middle are each inside one.
    for p in [(0.5, 0.5), (799.5, 0.5), (0.5, 599.5), (799.5, 599.5), (400.0, 300.0)] {
        assert!(tiles.iter().any(|t| p.0 >= t.at.0 && p.0 < t.at.0 + t.side && p.1 >= t.at.1 && p.1 < t.at.1 + t.side), "{p:?}");
    }
    // Between two zooms the tiles of the nearer are drawn at their scale: 12.4 draws zoom 12 tiles 256 * 2^0.4 across.
    let v = MapView::new(HOME.0, HOME.1, 12.4);
    assert!(near(v.visible(SIZE)[0].side, 256.0 * 2f64.powf(0.4), 1e-9));
    assert_eq!(v.visible(SIZE)[0].key.zoom, 12);
    // The tile where the place is, is where the place is drawn.
    let t = v.visible(SIZE)[0];
    let (px, py) = v.to_screen(HOME.0, HOME.1, SIZE);
    assert!(px >= t.at.0 && px < t.at.0 + t.side && py >= t.at.1 && py < t.at.1 + t.side);
}
