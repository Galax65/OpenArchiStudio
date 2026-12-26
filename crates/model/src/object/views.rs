//! What `object::views` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use crate::geom::P2;
use crate::view3d;
use crate::view3d::P3;
pub use openarchistudio_parametric::object::views::*;

/// Where the level plane at height `z` cuts closed mesh `tris`, as its outlines in plan (mm): each loop the plane cuts its
/// skin in, an outline and its holes alike, what the cut is drawn with ([`view3d::level_outlines`]). A ring's cut is its two
/// circles, never the pieces a region with a hole is made of ([`plan_cut`]).
pub fn plan_cut_outlines(tris: &[[P3; 3]], z: f64) -> Vec<Vec<P2>> {
    view3d::level_outlines(tris, z)
}

/// Where the level plane at height `z` cuts closed mesh `tris`, as rings in plan (mm). The same slicing a section's cut is
/// ([`view3d::slice`]), on the mesh turned so its height is the section's depth.
pub fn plan_cut(tris: &[[P3; 3]], z: f64) -> Vec<Vec<P2>> {
    let x0 = tris.iter().flatten().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let x1 = tris.iter().flatten().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
    if !x0.is_finite() || !x1.is_finite() {
        return Vec::new();
    }
    // x stays x, the height becomes the depth across the slicing plane, y becomes its height.
    let turned: Vec<[P3; 3]> = tris.iter().map(|t| t.map(|p| [p[0], p[2], p[1]])).collect();
    let from = x0 - 1.0;
    view3d::slice(&turned, P2(from, z), P2(1.0, 0.0), x1 - from + 1.0)
        .unwrap_or_default()
        .into_iter()
        .map(|ring| ring.into_iter().map(|q| P2(from + q.0, q.1)).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom;
    use crate::ids::Guid;
    use crate::object::ObjectDefinition;
    use serde_json::json;
    use std::collections::BTreeMap;

    /// A box 500 wide, 300 deep, `[z0, z1]` high, off to the east (+x) and the back (+y), and a plane of the object's own.
    fn boxed(z0: f64, z1: f64) -> ObjectDefinition {
        let mut f: ObjectDefinition = serde_json::from_value(json!({
            "category": "generic",
            "types": {"T": {}},
            "forms": [{"profile": [[500, 300], [1000, 300], [1000, 600], [500, 600]], "from": z0, "to": z1}],
        }))
        .unwrap();
        f.planes.push(crate::object::RefPlane {
            id: 0,
            guid: Guid::new(),
            name: "Edge".into(),
            start: [-400.0, -2000.0, 0.0],
            end: [-400.0, 2000.0, 0.0],
            up: [0.0, 0.0, 1.0],
            reference: Default::default(),
            defines_origin: false,
            subcategory: None,
            level: false,
            pivot: None,
            turned: None,
        });
        f
    }

    /// A ring 100 in and 300 out, `high` tall, turned `turn` degrees about the object's up axis.
    fn revolved(high: f64, turn: f64) -> ObjectDefinition {
        let corners = [[100.0, 0.0], [300.0, 0.0], [300.0, high], [100.0, high], [100.0, 0.0]];
        let mut lines: Vec<serde_json::Value> = corners.windows(2).map(|w| json!({"start": w[0], "end": w[1]})).collect();
        lines.push(json!({"start": [0, 0], "end": [0, 1], "axis": true}));
        serde_json::from_value(json!({
            "category": "generic", "types": {"T": {}},
            "forms": [{"host": {"plane": crate::object::CENTER_FRONT_BACK}, "sketch": lines, "to": turn}],
        }))
        .unwrap()
    }

    /// Where a whole revolve crosses the cut, its cut is two loops, the circles 100 and 300 out, where the regions it covers
    /// are more (a region has no hole); a box's cut is the one loop its region is, as before.
    #[test]
    fn a_cut_is_outlined_by_its_loops() {
        let tris = |f: &ObjectDefinition| f.pieces(&f.values("T", &BTreeMap::new()).unwrap()).unwrap().remove(0).tris;
        let ring = tris(&revolved(2000.0, 360.0));
        let outlines = plan_cut_outlines(&ring, 1200.0);
        assert_eq!(outlines.len(), 2, "two loops: {outlines:?}");
        // Each loop all on one circle, one the inner, one the outer.
        let on = |o: &[P2], r: f64| o.iter().all(|q| (q.0.hypot(q.1) - r).abs() < 5.0);
        assert!(outlines.iter().any(|o| on(o, 100.0)) && outlines.iter().any(|o| on(o, 300.0)), "{outlines:?}");
        assert!(plan_cut(&ring, 1200.0).len() > 2, "the regions are the ring in pieces");
        // A box: one loop, the same as its one region.
        let boxed = tris(&boxed(0.0, 2000.0));
        let (outlines, regions) = (plan_cut_outlines(&boxed, 1200.0), plan_cut(&boxed, 1200.0));
        assert_eq!((outlines.len(), regions.len()), (1, 1));
        assert!((geom::area(&outlines[0]) - geom::area(&regions[0])).abs() < 1e-3);
        assert!((geom::area(&outlines[0]) - 500.0 * 300.0).abs() < 1e-3, "{}", geom::area(&outlines[0]));
        assert!(plan_cut_outlines(&boxed, 2500.0).is_empty());
    }
}
