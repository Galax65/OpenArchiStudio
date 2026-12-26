//! What `snap` has beside its part in `openarchistudio-model`.

pub use openarchistudio_exchange::snap::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::P2;
    use crate::model::Element;

    const REACH: Reach = Reach { point: 100.0, line: 60.0 };

    #[test]
    fn a_sketch_in_a_big_plan_snaps_as_quickly_as_it_has_walls_near_it() {
        let m = crate::sample::highrise(20).unwrap();
        let level = m.levels()[0].0;
        // By the service core's corner, where walls of every storey meet.
        let p = P2(18030.0, 12020.0);
        let sk = |_: ()| Sketch { view: level, lines: &[], editing: None };
        let before = BUILT.with(std::cell::Cell::get);
        let f = in_sketch(&m, sk(()), p, REACH, &[], false, &Snaps::default());
        let built = BUILT.with(std::cell::Cell::get) - before;
        let walls = m.elements.values().filter(|e| matches!(e, Element::Wall(_))).count();
        eprintln!("{walls} walls: in_sketch built {built} outlines -> {f:?}");
        assert!(f.kind == Kind::Endpoint && f.at.dist(P2(18000.0, 12000.0)) < 400.0, "a corner of the core's walls: {f:?}");
        // The outlines of the walls near the cursor, not of the hundreds there are.
        assert!(built <= MAX_OUTLINES && built * 10 < walls, "{built} outlines built of {walls} walls");
    }
}
