//! A rectangular dining set describes the whole grouping with A and B.
//! Keep the top, chair rows and their clearances inside that footprint.
use super::{MAX_ROW_CHAIRS, Object, Params, Shape, json};

pub(super) struct Set {
    along_width: usize,
    along_depth: usize,
    sides: bool,
    ends: bool,
}

impl Set {
    pub fn read(p: &Params) -> Option<Self> {
        let close = |a: f64, b: f64| (a - b).abs() < 0.001;
        let pair = |first, second| {
            if !p.has(first) || !p.has(second) || p.get(first) != p.get(second) {
                return None;
            }
            match p.get(first) {
                0. => Some(false),
                1. => Some(true),
                _ => None,
            }
        };
        let row = |key| {
            let n = p.get(key);
            (n.fract() == 0. && (1.0..=MAX_ROW_CHAIRS as f64).contains(&n)).then_some(n as usize)
        };
        let sides = pair("topside", "bchairbottom")?;
        let ends = pair("bchairleft", "rightside")?;
        let along_width = row("numchairsx")?;
        let along_depth = row("numchairsy")?;
        let [w, d, h] = ["tablew", "tabled", "tableh"].map(|k| p.get(k));
        let [cw, cd, ch] = ["chairw", "chaird", "chairh"].map(|k| p.get(k));
        let margin = 2. * (cd + p.get("chairtabledist"));
        let gauge = p.get("gs_leg");
        let seat = p.get("gs_seat_height");
        let top = p.get("gs_top_thk");
        let overhang = [p.get("tbo"), p.get("tboy")];
        // Only accept opposed rows with the same margin. Their footprint
        // and both half-widths determine a common centre for the insert.
        ((sides || ends)
            && ["chairtabledist", "tbo", "tboy", "gs_top_mat", "gs_leg_mat", "gs_seat_mat"].iter().all(|k| p.has(k))
            && close(w, 2. * p.get("tablehalfw"))
            && close(d, 2. * p.get("tablehalfd"))
            && close(p.get("a"), if ends { w + margin } else { w })
            && close(p.get("b"), if sides { d + margin } else { d })
            && close(p.get("zzyzx"), ch)
            && ch >= h
            && top > 0.
            && seat < h - top
            && seat > gauge
            && gauge > 0.
            && 2. * gauge < cw.min(cd)
            && 2. * (overhang[0] + gauge) < w
            && 2. * (overhang[1] + gauge) < d
            && (!sides || cw * along_width as f64 <= w)
            && (!ends || cw * along_depth as f64 <= d))
            .then_some(Self { along_width, along_depth, sides, ends })
    }

    pub fn build(self, obj: &mut Object<'_>) {
        let top = obj.finish("TopFinish", &["gs_top_mat"]);
        let legs = obj.finish("SupportFinish", &["gs_leg_mat"]);
        let seat = obj.finish("SeatFinish", &["gs_seat_mat"]);
        let frame = obj.finish("FrameFinish", &["gs_frame_mat"]);
        let back = obj.finish("BackFinish", &["gs_back_mat"]);
        let s = &mut obj.shape;
        for (field, key) in [
            ("TopHeight", "tableh"),
            ("TopThickness", "gs_top_thk"),
            ("OverhangX", "tbo"),
            ("OverhangY", "tboy"),
            ("LegWidth", "gs_leg"),
            ("ChairWidth", "chairw"),
            ("ChairDepth", "chaird"),
            ("SeatHeight", "gs_seat_height"),
            ("ChairGap", "chairtabledist"),
        ] {
            s.dims[field] = json!(obj.p.get(key));
        }
        s.dims["ChairsAlongWidth"] = json!(self.along_width);
        s.dims["ChairsAlongDepth"] = json!(self.along_depth);
        s.dims["SideRows"] = json!(self.sides);
        s.dims["EndRows"] = json!(self.ends);
        s.derive([
            ("TopWidth", "length", "if(EndRows, Width - 2 * (ChairDepth + ChairGap), Width)"),
            ("TopDepth", "length", "if(SideRows, Depth - 2 * (ChairDepth + ChairGap), Depth)"),
            ("PitchX", "length", "TopWidth / ChairsAlongWidth"),
            ("PitchY", "length", "TopDepth / ChairsAlongDepth"),
        ]);
        let under = "TopHeight - TopThickness";
        s.block(["-TopWidth / 2", "TopWidth / 2"], [under, "TopHeight"], ["-TopDepth / 2", "TopDepth / 2"], top);
        for x in ["-TopWidth / 2 + OverhangX", "TopWidth / 2 - OverhangX - LegWidth"] {
            for y in ["-TopDepth / 2 + OverhangY", "TopDepth / 2 - OverhangY - LegWidth"] {
                s.block([x, &format!("{x} + LegWidth")], ["0", under], [y, &format!("{y} + LegWidth")], legs);
            }
        }
        for along_x in [true, false] {
            for far in [true, false] {
                row(s, along_x, far, [frame, seat, back]);
            }
        }
    }
}

fn row(s: &mut Shape, along_x: bool, far: bool, [frame, seat, back]: [&str; 3]) {
    let (length, pitch, span, visible, repeat) = if along_x {
        ("TopWidth", "PitchX", "Depth", "SideRows", json!([["ChairsAlongWidth", "PitchX", 0, 0]]))
    } else {
        ("TopDepth", "PitchY", "Width", "EndRows", json!([["ChairsAlongDepth", 0, "PitchY", 0]]))
    };
    let left = format!("({pitch} - {length} - ChairWidth) / 2");
    let right = format!("({pitch} - {length} + ChairWidth) / 2");
    let lo = if far { format!("{span} / 2 - ChairDepth") } else { format!("-{span} / 2") };
    let hi = if far { format!("{span} / 2") } else { format!("-{span} / 2 + ChairDepth") };
    let mut add = |width: [&str; 2], depth: [&str; 2], z, material| {
        let (x, y) = if along_x { (width, depth) } else { (depth, width) };
        s.block(x, z, y, material);
        if let Some(f) = s.forms.last_mut() {
            f["repeat"] = repeat.clone();
            f["visible"] = json!(visible);
        }
    };
    let leg_top = "SeatHeight - LegWidth";
    let first = format!("{lo} + LegWidth");
    let last = format!("{hi} - LegWidth");
    let front_leg = [lo.as_str(), first.as_str()];
    let rear_leg = [last.as_str(), hi.as_str()];
    for x in [&left, &format!("{right} - LegWidth")] {
        for y in [front_leg, rear_leg] {
            add([x, &format!("{x} + LegWidth")], y, ["0", leg_top], frame);
        }
    }
    add([&left, &right], [&lo, &hi], [leg_top, "SeatHeight"], seat);
    add([&left, &right], if far { rear_leg } else { front_leg }, ["SeatHeight", "Height"], back);
}

#[test]
fn dining_group_uses_its_verified_centre_and_keeps_editable_chair_rows() {
    use super::{Compatibility, ObjectDefinitions, Progress, Session};
    use std::collections::{BTreeMap, HashMap};

    let dining = |bottom| {
        Params::from_numbers([
            ("a", 1600.),
            ("b", 1740.),
            ("zzyzx", 880.),
            ("tablew", 1600.),
            ("tabled", 820.),
            ("tablehalfw", 800.),
            ("tablehalfd", 410.),
            ("tableh", 720.),
            ("gs_leg", 35.),
            ("gs_top_thk", 30.),
            ("chairw", 380.),
            ("chaird", 425.),
            ("chairh", 880.),
            ("gs_seat_height", 410.),
            ("chairtabledist", 35.),
            ("numchairsx", 2.),
            ("numchairsy", 1.),
            ("topside", 1.),
            ("bchairbottom", bottom),
            ("bchairleft", 0.),
            ("rightside", 0.),
            ("tbo", 60.),
            ("tboy", 85.),
            ("gs_top_mat", 1.),
            ("gs_leg_mat", 2.),
            ("gs_seat_mat", 3.),
        ])
    };
    assert!(super::input_anchor(&dining(0.), 1.6, 1.74).is_none());
    let p = dining(1.);
    assert_eq!(super::input_anchor(&p, 1.6, 1.74), Some([0, 0]));
    let shape = Shape { dims: json!({"Width":1600,"Depth":1740,"Height":880}), source: Some("example".into()), ..Shape::default() };
    let surfaces = HashMap::new();
    let mut object = Object { p: &p, shape, w: 1600., d: 1740., h: 880., surfaces: &surfaces };
    let (category, label) = object.assemble(0.);
    let mut definitions = ObjectDefinitions::default();
    definitions.register(category, label, object.shape, None);
    let mut s = Session::new();
    definitions.install(&mut s, &Progress::new(), &mut Compatibility::default()).unwrap();
    let def = &s.model.objects[label];
    let initial = def.values("Standard", &BTreeMap::new()).unwrap();
    assert_eq!(def.pieces(&initial).unwrap().len(), 5 + 6 * 4);
    let changes = BTreeMap::from([("EndRows".into(), json!(true)), ("Width".into(), json!(2520)), ("ChairsAlongWidth".into(), json!(3))]);
    let adjusted = def.values("Standard", &changes).unwrap();
    assert_eq!(def.pieces(&adjusted).unwrap().len(), 5 + 6 * 8);
}
