//! A rebated frame, an opening sash and an optional fixed arched light.
//! Dimensions and pane counts are editable. A transom and the resolution
//! of the crown remain part of the type.
use super::*;

const REVEAL: &str = "Frame - Rebate";
const INSET: &str = "Frame - Rebate + Sash";
const STOP: &str = "FrameFace - Depth + RebateDepth";
const LEAF: [&str; 2] = ["FrameFace - Depth + RebateDepth - SashDepth", STOP];
const CENTRE: &str = "FrameFace - Depth + RebateDepth - SashDepth / 2";
const SASH: &str = "SashFinish";

fn crown(inset: &str, steps: usize) -> Vec<Value> {
    (0..=steps)
        .map(|i| {
            let (sin, cos) = (std::f64::consts::PI * i as f64 / steps as f64).sin_cos();
            let x = format!("(Width / 2 - ({inset})) * {cos:.10}");
            let z = format!("Shoulder + (Height - Shoulder - ({inset})) * {sin:.10}");
            json!([x, z])
        })
        .collect()
}

fn light(inset: &str, base: &str, steps: usize) -> Vec<Value> {
    let mut profile = crown(inset, steps);
    if base != "Shoulder" {
        profile.push(json!([format!("{L} + ({inset})"), base]));
        profile.push(json!([format!("{R} - ({inset})"), base]));
    }
    profile
}

fn jambs(outer: &str, inner: &str, bottom: &str, steps: usize) -> Vec<Value> {
    let mut rim = crown(outer, steps);
    rim.push(json!([format!("{L} + ({outer})"), bottom]));
    rim.push(json!([format!("{L} + ({inner})"), bottom]));
    rim.extend(crown(inner, steps).into_iter().rev());
    rim.push(json!([format!("{R} - ({inner})"), bottom]));
    rim.push(json!([format!("{R} - ({outer})"), bottom]));
    rim
}

fn pane(s: &mut Shape, profile: Vec<Value>, centre: &str) {
    s.forms.push(json!({"plane":"xz", "profile":profile, "material":PANEL,
        "from":format!("{centre} - Glass / 2"), "to":format!("{centre} + Glass / 2")}));
}

#[derive(Clone, Copy, PartialEq)]
enum Light {
    ArchedSash,
    FixedFanlight,
    LowerSash,
}

struct Bars {
    columns: usize,
    rows: usize,
    light: Light,
}

const MAX_FIELDS: usize = 12;
const MAX_FAN_ROWS: usize = 6;

/// The first and last panes meet the sash. Only the inner panes have
/// a bar at both ends, and can be copied at the same pitch.
struct Field {
    lo: String,
    hi: String,
    when: String,
    copies: Option<Value>,
}

fn fields(count: &str, pitch: &str, base: &str, start: &str, end: &str, horizontal: bool) -> [Field; 3] {
    let n = format!("{count} - 2");
    let row = if horizontal { json!([n, pitch, 0, 0]) } else { json!([n, 0, 0, pitch]) };
    [
        Field { lo: start.into(), hi: format!("if({count} = 1, {end}, {base} + {pitch} - Bar / 2)"), when: "1".into(), copies: None },
        Field {
            lo: format!("{base} + {pitch} + Bar / 2"),
            hi: format!("{base} + 2 * {pitch} - Bar / 2"),
            when: format!("{count} > 2"),
            copies: Some(row),
        },
        Field { lo: format!("{base} + ({count} - 1) * {pitch} + Bar / 2"), hi: end.into(), when: format!("{count} > 1"), copies: None },
    ]
}

fn array(s: &mut Shape, visible: String, axes: impl Iterator<Item = Value>) {
    if let Some(f) = s.forms.last_mut() {
        f["visible"] = json!(visible);
        f["repeat"] = Value::Array(axes.collect());
    }
}

impl Bars {
    fn inputs(&self, s: &mut Shape) {
        let mut count = |key: &'static str, id: &str, label: &str, value: usize, max: usize, check: &str| {
            s.dims[key] = json!(value);
            s.counts.insert(key, json!({"id":id,"min":1,"max":max,"labels":{"ru":label},"valid_if":check}));
        };
        if self.light == Light::FixedFanlight {
            count(
                "FanlightColumns",
                "fanlight_columns",
                "Столбцы фрамуги",
                self.columns,
                MAX_FIELDS,
                "and(FanPitchX > Bar, (FanlightColumns / 2 - 1) * FanPitchX + Bar / 2 < (Width / 2 - Frame) * sqrt(max(0, 1 - LastBarRatio * LastBarRatio)))",
            );
            count("FanlightRows", "fanlight_rows", "Ряды фрамуги", self.rows, MAX_FAN_ROWS, "FanPitchZ > Bar");
            s.derive([
                ("FanPitchX", "length", "(Width - 2 * (Frame - Rebate)) / FanlightColumns"),
                ("FanPitchZ", "length", "(Height - Frame - Shoulder) / FanlightRows"),
                ("LastBarRatio", "number", "1 - 1 / FanlightRows + Bar / (2 * (Height - Frame - Shoulder))"),
            ]);
        } else {
            count(
                "PaneColumns",
                "pane_columns",
                "Столбцы створки",
                self.columns,
                MAX_FIELDS,
                "and(Bar > 0, BarDepth > 0, PanePitchX > Bar + max(0, Sash - Rebate))",
            );
            let (pitch, check) = if self.light == Light::LowerSash {
                ("(Shoulder - Transom - Frame) / PaneRows", "and(PanePitchZ > Bar + max(0, Sash - Rebate), Transom > Rebate)")
            } else {
                (
                    "(Height - 2 * Frame) / PaneRows",
                    "and(PanePitchZ > Bar + max(0, Sash - Rebate), Height - Frame - PanePitchZ + Bar / 2 <= Shoulder, Height - Shoulder > Frame - Rebate + Sash)",
                )
            };
            count("PaneRows", "pane_rows", "Ряды створки", self.rows, MAX_FIELDS, check);
            s.derive([("PanePitchX", "length", "(Width - 2 * Frame) / PaneColumns"), ("PanePitchZ", "length", pitch)]);
        }
    }

    // The vertical bars run through. Divide the horizontal bars between
    // them so the intersections do not count twice in the bill of materials.
    fn draw(&self, s: &mut Shape) {
        self.inputs(s);
        let fan = self.light == Light::FixedFanlight;
        let divided = self.light == Light::LowerSash;
        let (cols, rows, dx, dz, base, inset, centre) = if fan {
            ("FanlightColumns", "FanlightRows", "FanPitchX", "FanPitchZ", REVEAL, "Frame", "FrameFace - Depth / 2")
        } else {
            ("PaneColumns", "PaneRows", "PanePitchX", "PanePitchZ", "Frame", INSET, CENTRE)
        };
        let from = format!("{centre} - BarDepth / 2");
        let to = format!("{centre} + BarDepth / 2");
        let radius = format!("(Width / 2 - ({inset}))");
        let rise = format!("(Height - Shoulder - ({inset}))");
        let foot = if fan { "Shoulder" } else { inset };
        let lower = if fan { "Shoulder" } else { "Frame" };
        let head = "Shoulder - Transom + Rebate - Sash";
        let left = format!("({base}) - Width / 2");
        if divided {
            s.block([&format!("{left} + {dx} - Bar / 2"), &format!("{left} + {dx} + Bar / 2")], [foot, head], [&from, &to], SASH);
            array(s, format!("{cols} > 1"), std::iter::once(json!([format!("{cols} - 1"), dx, 0, 0])));
        } else {
            // Different crown heights prevent a simple translation.
            for col in 1..MAX_FIELDS {
                let axis = format!("{left} + {col} * {dx}");
                let mut bar = vec![json!([format!("{axis} - Bar / 2"), foot]), json!([format!("{axis} + Bar / 2"), foot])];
                for n in (0..=4).rev() {
                    let x = format!("{axis} + ({} / 4 - 0.5) * Bar", n);
                    let ratio = format!("(({x}) / {radius})");
                    let z = format!("Shoulder + {rise} * sqrt(max(0, 1 - {ratio} * {ratio}))");
                    bar.push(json!([x, z]));
                }
                s.forms.push(json!({"plane":"xz","profile":bar,"from":from,"to":to,"material":SASH,
                    "visible":format!("{cols} > {col}")}));
            }
        }
        let across = fields(cols, dx, &left, &format!("-{radius}"), &radius, true);
        let along = fields(rows, dz, lower, inset, head, false);
        for x in &across {
            if divided {
                for z in &along {
                    pane(s, vec![json!([x.lo, z.lo]), json!([x.hi, z.lo]), json!([x.hi, z.hi]), json!([x.lo, z.hi])], centre);
                    array(s, format!("and({},{})", x.when, z.when), x.copies.iter().chain(&z.copies).cloned());
                }
            }
            if fan && x.copies.is_none() {
                continue;
            }
            s.block([&x.lo, &x.hi], [&format!("{lower} + {dz} - Bar / 2"), &format!("{lower} + {dz} + Bar / 2")], [&from, &to], SASH);
            let vertical = json!([format!("{rows} - 1"), 0, 0, dz]);
            array(s, format!("and({}, {rows} > 1)", x.when), x.copies.iter().cloned().chain(std::iter::once(vertical)));
        }
        if fan {
            // End bars follow the arch at both edges and at mid-height.
            // A single column has both curved ends on one and the same bar.
            for row in 1..MAX_FAN_ROWS {
                let mid = format!("Shoulder + {row} * {dz}");
                let z0 = format!("{mid} - Bar / 2");
                let z1 = format!("{mid} + Bar / 2");
                let edge = |z: &str| {
                    let t = format!("(({z} - Shoulder) / {rise})");
                    format!("{radius} * sqrt(max(0, 1 - {t} * {t}))")
                };
                for (first, last) in [(true, true), (true, false), (false, true)] {
                    let a = |z: &str| if first { format!("-{}", edge(z)) } else { across[2].lo.clone() };
                    let b = |z: &str| if last { edge(z) } else { across[0].hi.clone() };
                    let mut bar = vec![json!([a(&z0), z0]), json!([b(&z0), z0])];
                    if last {
                        bar.push(json!([b(&mid), mid]));
                    }
                    bar.extend([json!([b(&z1), z1]), json!([a(&z1), z1])]);
                    if first {
                        bar.push(json!([a(&mid), mid]));
                    }
                    let side = if first && last { "= 1" } else { "> 1" };
                    s.forms.push(json!({"plane":"xz","profile":bar,"from":from,"to":to,"material":SASH,
                        "visible":format!("and({cols} {side}, {rows} > {row})")}));
                }
            }
        }
    }
}
/// The rise is measured from the spring line, which can be below the
/// sill. Resolve the circular segments before clipping the first chord.
/// The two axes of the normalized sketch remain live on a resize.
pub(super) fn opening(p: &Params, height: f64, rise: f64, width: f64) -> Vec<Value> {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let half = width * 0.5;
    let resolution = p.first(&["gs_res"], 64.).clamp(16., 256.);
    let steps = |angle: f64| (angle * resolution / TAU).round().max(1.) as usize;
    let side = p.get("shr");
    let mut quarter = Vec::new();
    if side > 0. && side < rise && rise < half {
        // Tangent circles. The outer centre is on the spring line,
        // the crown centre on the axis. Their distance is R - side.
        let dx = half - side;
        let dh = rise - side;
        let radius = side + (dx * dx + dh * dh) / (2. * dh);
        let turn = (radius - rise).atan2(dx);
        let n = steps(turn);
        for k in 0..n {
            let (s, c) = (turn * k as f64 / n as f64).sin_cos();
            quarter.push((dx + side * c, height - rise + side * s));
        }
        let n = steps(FRAC_PI_2 - turn);
        for k in 0..=n {
            let (s, c) = (turn + (FRAC_PI_2 - turn) * k as f64 / n as f64).sin_cos();
            quarter.push((radius * c, height - radius * (1. - s)));
        }
    } else {
        // The chord and sagitta fix the radius of a segmental arch.
        // Fall back to an elliptical half profile for a taller opening.
        let circular = rise <= half;
        let angle = if circular { 2. * rise.atan2(half) } else { FRAC_PI_2 };
        let radius = (half * half + rise * rise) / (2. * rise);
        let n = steps(angle);
        for k in 0..=n {
            let (s, c) = (angle * (n - k) as f64 / n as f64).sin_cos();
            let x = if circular { radius } else { half };
            let z = if circular { radius } else { rise };
            quarter.push((x * s, height - z * (1. - c)));
        }
    }
    let first = quarter.iter().position(|&(_, z)| z > 1e-6).unwrap_or(0);
    if first > 0 {
        let (x, z) = quarter[first - 1];
        let (u, v) = quarter[first];
        quarter[first - 1] = (x - z * (u - x) / (v - z), 0.);
        quarter.drain(..first - 1);
    }
    let mut profile = Vec::new();
    if height > rise + 0.01 {
        profile.extend([json!([L, 0]), json!([R, 0])]);
    }
    let mirrored = quarter.iter().rev().skip(1).map(|&(x, z)| (-x, z));
    for (x, z) in quarter.iter().copied().chain(mirrored) {
        let x = format!("{}Width * {:.12}", if x < 0. { "-" } else { "" }, x.abs() / width);
        let z = format!("Height - Height * RatioRise * {:.12}", (height - z).max(0.) / rise.min(height));
        profile.push(json!([x, z]));
    }
    profile
}

fn reveal(s: &mut Shape, p: &Params, steps: usize) -> bool {
    let Some(detail) = SteppedReveal::read(p) else { return false };
    let spring = p.get("gs_shoulderheight");
    if detail.sill >= spring || detail.step >= p.get("b") - spring {
        return false;
    }
    let outline = |inset, base| {
        let ring = light(inset, base, steps);
        (0..ring.len()).map(|i| json!({"start":ring[i],"end":ring[(i+1)%ring.len()]})).collect()
    };
    let outer_sill = if detail.sill > 0. { "RevealSill" } else { "0" };
    let (throat, mouth) =
        if detail.clearance > 0. { ("-RevealClearance", "-RevealClearance - RevealFlare") } else { ("0", "-RevealFlare") };
    // A flush sill stays level across the jamb flare.
    let inner_sill = if detail.sill > 0. { throat } else { "0" };
    detail.cut(s, outline("RevealStep", outer_sill), outline("0", "0"), outline(throat, inner_sill), outline(mouth, inner_sill))
}

pub(super) fn build(s: &mut Shape, p: &Params, frame: f64, depth: f64, sash_finish: &str) -> bool {
    let w = p.get("a");
    let h = p.get("b");
    let spring = p.get("gs_shoulderheight");
    let rebate = p.get("gs_rebate_width");
    let stop = p.get("gs_rebate_depth");
    let sash = p.get("gs_sash_width");
    let thickness = p.get("gs_sash_thk");
    let bar = p.get("gw");
    let bar_depth = p.get("gth");
    let columns = p.get("vgn_01") as usize;
    let rows = p.get("hgn_01") as usize;
    let transom = p.get("gs_utrans") != 0.;
    let rail = p.get("gs_utrans_w");
    let inset = frame - rebate + sash;
    let upper = if transom { spring - rail } else { h - frame };
    if p.get("bsemicirculararchtop") != 1.
        || p.get("imullionstyle_01") != 2.
        || p.get("imullionposition") != 3.
        || !(1..=MAX_FIELDS).contains(&columns)
        || !(1..=MAX_FIELDS).contains(&rows)
        || p.get("vgn_01") != columns as f64
        || p.get("hgn_01") != rows as f64
        || !(0. < rebate && rebate < frame && 0. < stop && stop < depth)
        || !(0. < sash && thickness >= stop && bar > 0. && bar_depth > 0.)
        || w <= 2. * inset
        || spring <= inset
        || h - spring <= inset
        || (w - 2. * frame) / columns as f64 <= bar + (inset - frame).max(0.)
        || (upper - frame) / rows as f64 <= bar + (inset - frame).max(0.)
        || (!transom && upper - (upper - frame) / rows as f64 + bar / 2. > spring)
        || (transom && (rail <= rebate || p.get("imullionstyle_02") != 2.))
    {
        return false;
    }
    let top_cols = p.get("vgn_02") as usize;
    let top_rows = p.get("hgn_02") as usize;
    if transom {
        if !(1..=MAX_FIELDS).contains(&top_cols)
            || !(1..=MAX_FAN_ROWS).contains(&top_rows)
            || p.get("vgn_02") != top_cols as f64
            || p.get("hgn_02") != top_rows as f64
            || 2 * columns * rows + top_cols * top_rows + 12 > openarchistudio_core::object::MAX_FORMS
        {
            return false;
        }
        let radius = w / 2. - frame;
        let rise = h - spring - frame;
        let step = (w - 2. * (frame - rebate)) / top_cols as f64;
        let last = (top_cols as f64 / 2. - 1.) * step + bar / 2.;
        let t = 1. - 1. / top_rows as f64 + bar / (2. * rise);
        if step <= bar || rise <= bar * top_rows as f64 || last >= radius * (1. - t * t).sqrt() {
            return false;
        }
    }
    let steps = ((p.get("gs_res") as usize) / 4).clamp(4, 32) * 2;
    for (key, value) in
        [("Rebate", rebate), ("RebateDepth", stop), ("Sash", sash), ("SashDepth", thickness), ("Bar", bar), ("BarDepth", bar_depth)]
    {
        s.dims[key] = json!(value);
    }
    s.dims[SASH] = json!(sash_finish);
    s.bare_panes = true;
    if !reveal(s, p, steps) {
        s.forms.push(json!({"void":true,"cuts":"host","plane":"xz","profile":light("0","0",steps),
            "from":"-Wall Thickness / 2 - 1","to":"Wall Thickness / 2 + 1"}));
    }
    s.forms.push(json!({"plane":"xz","profile":jambs("0","Frame","Frame",steps),"from":BACK,"to":FACE,"material":FRAME}));
    s.block([L, R], ["0", "Frame"], DEPTH, FRAME);
    let left = "-Width / 2 + Frame - Rebate";
    let right = "Width / 2 - Frame + Rebate";
    let a = "-Width / 2 + Frame - Rebate + Sash";
    let b = "Width / 2 - Frame + Rebate - Sash";
    // Only the rebate cuts previous forms. The host void never trims the frame.
    if transom {
        s.dims["Transom"] = json!(rail);
        s.block([A, B], ["Shoulder - Transom", "Shoulder"], DEPTH, FRAME);
        s.forms.push(json!({"void":true,"cuts":"forms","plane":"xz",
            "profile":[[left,REVEAL],[right,REVEAL],[right,"Shoulder - Transom + Rebate"],[left,"Shoulder - Transom + Rebate"]],
            "from":"FrameFace - Depth - 1","to":STOP}));
        let centre = "FrameFace - Depth / 2";
        pane(s, light("Frame", "Shoulder", steps), centre);
        Bars { columns: top_cols, rows: top_rows, light: Light::FixedFanlight }.draw(s);
        let head = "Shoulder - Transom + Rebate - Sash";
        for side in [[left, a], [b, right]] {
            s.block(side, [INSET, head], LEAF, SASH);
        }
        s.block([left, right], [head, "Shoulder - Transom + Rebate"], LEAF, SASH);
    } else {
        s.forms.push(json!({"void":true,"cuts":"forms","plane":"xz","profile":light(REVEAL,REVEAL,steps),
            "from":"FrameFace - Depth - 1","to":STOP}));
        s.forms.push(json!({"plane":"xz","profile":jambs(REVEAL,INSET,INSET,steps),"from":LEAF[0],"to":LEAF[1],"material":SASH}));
        pane(s, light(INSET, INSET, steps), CENTRE);
    }
    s.block([left, right], [REVEAL, INSET], LEAF, SASH);
    let light = if transom { Light::LowerSash } else { Light::ArchedSash };
    Bars { columns, rows, light }.draw(s);
    true
}

#[test]
fn arched_window_fields_resize_both_grids_without_moving_the_host_cut() {
    for transom in [false, true] {
        let p = Params::from_numbers([
            ("a", 1400.),
            ("b", 2000.),
            ("gs_shoulderheight", 1450.),
            ("gs_rebate_width", 12.),
            ("gs_rebate_depth", 24.),
            ("gs_sash_width", 52.),
            ("gs_sash_thk", 54.),
            ("gw", 18.),
            ("gth", 26.),
            ("bsemicirculararchtop", 1.),
            ("imullionposition", 3.),
            ("imullionstyle_01", 2.),
            ("vgn_01", 2.),
            ("hgn_01", 3.),
            ("gs_utrans", f64::from(transom)),
            ("gs_utrans_w", 80.),
            ("imullionstyle_02", 2.),
            ("vgn_02", 2.),
            ("hgn_02", 2.),
        ]);
        let mut shape = Shape {
            dims: json!({"Width":1400,"Height":2000,"Shoulder":1450,"Sill Height":700,
          "Frame":70,"Depth":96,"Reveal":15,"Glass":8,"FrameFinish":"","PanelFinish":""}),
            ..Default::default()
        };
        assert!(build(&mut shape, &p, 70., 96., ""));
        shape.finish_panes(PANEL);
        let mut objects = ObjectDefinitions::default();
        objects.register("window", "Sash", shape, None);
        let mut session = Session::new();
        objects.install(&mut session, &Progress::new(), &mut Compatibility::default()).unwrap();
        let def = &session.model.objects["Sash"];
        let initial = def.values_in("Standard", &BTreeMap::new(), 300.).unwrap();
        let hole = def.host_voids(&initial).unwrap();
        assert_eq!(hole.len(), 1);
        let pieces = def.pieces(&initial).unwrap();
        assert_eq!(pieces.iter().filter(|p| p.no_volume).count(), if transom { 7 } else { 1 });
        let mut local = BTreeMap::from([("PaneColumns".into(), json!(1)), ("PaneRows".into(), json!(1))]);
        if transom {
            local.insert("FanlightColumns".into(), json!(1));
            local.insert("FanlightRows".into(), json!(1));
        }
        let plain = def.values_in("Standard", &local, 300.).unwrap();
        let fixed = def.pieces(&plain).unwrap().len();
        assert_eq!(def.host_voids(&plain).unwrap(), hole);
        assert_eq!(pieces.len() - fixed, if transom { 13 } else { 5 });
        local.insert("PaneColumns".into(), json!(4));
        local.insert("PaneRows".into(), json!(3));
        if transom {
            local.insert("FanlightColumns".into(), json!(3));
            local.insert("FanlightRows".into(), json!(3));
        }
        let grid = def.values_in("Standard", &local, 300.).unwrap();
        assert_eq!(def.pieces(&grid).unwrap().len() - fixed, if transom { 30 } else { 11 });
        assert_eq!(def.host_voids(&grid).unwrap(), hole);
        local.insert("Width".into(), json!(1600));
        let wider = def.values_in("Standard", &local, 300.).unwrap();
        assert_ne!(def.host_voids(&wider).unwrap(), hole);
        assert_eq!(def.pieces(&wider).unwrap().len() - fixed, if transom { 30 } else { 11 });
        if transom {
            local.insert("FanlightColumns".into(), json!(12));
            local.insert("FanlightRows".into(), json!(6));
        } else {
            local.insert("PaneRows".into(), json!(5));
        }
        assert!(def.values_in("Standard", &local, 300.).is_err());
    }
}
