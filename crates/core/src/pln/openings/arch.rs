//! A rebated frame, an opening sash and an optional fixed arched light.
//! Dimensions are live object parameters. Only the topology (bar counts,
//! transom and the number of segments around the crown) is type-specific.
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

impl Bars {
    // The vertical bars run through. Divide the horizontal bars between
    // them so the intersections do not count twice in the bill of materials.
    fn draw(&self, s: &mut Shape) {
        let Self { columns, rows, light } = *self;
        let fan = light == Light::FixedFanlight;
        let divided = light == Light::LowerSash;
        let inset = if fan { "Frame" } else { INSET };
        let base = if fan { REVEAL } else { "Frame" };
        let top = if divided { "Shoulder - Transom" } else { TOP };
        let centre = if fan { "FrameFace - Depth / 2" } else { CENTRE };
        let from = format!("{centre} - BarDepth / 2");
        let to = format!("{centre} + BarDepth / 2");
        let radius = format!("(Width / 2 - ({inset}))");
        let rise = format!("(Height - Shoulder - ({inset}))");
        let foot = if fan { "Shoulder" } else { inset };
        let mut start = format!("-{radius}");
        for col in 1..=columns {
            let axis = format!("({} / {} - 0.5) * (Width - 2 * ({base}))", col, columns);
            let end = if col == columns { radius.clone() } else { format!("{axis} - Bar / 2") };
            if col < columns {
                let right = format!("{axis} + Bar / 2");
                if !divided {
                    let mut bar = vec![json!([end, foot]), json!([right, foot])];
                    for n in (0..=4).rev() {
                        let x = format!("{axis} + ({} / 4 - 0.5) * Bar", n);
                        let ratio = format!("(({x}) / {radius})");
                        let z = format!("Shoulder + {rise} * sqrt(max(0, 1 - {ratio} * {ratio}))");
                        bar.push(json!([x, z]));
                    }
                    s.forms.push(json!({"plane":"xz","profile":bar,"from":from,"to":to,"material":SASH}));
                } else {
                    s.block([&end, &right], [inset, "Shoulder - Transom + Rebate - Sash"], [&from, &to], SASH);
                }
            }
            let mut bottom = inset.to_owned();
            for row in 1..=rows {
                let lower = if fan { "Shoulder" } else { "Frame" };
                let axis = format!("{lower} + ({top} - {lower}) * {row} / {rows}");
                let z0 = format!("{axis} - Bar / 2");
                let z1 = format!("{axis} + Bar / 2");
                // The rectangular sash has separate panes. The curved
                // lights have a single pane with the grid applied to it.
                if divided {
                    let head = if row == rows { "Shoulder - Transom + Rebate - Sash" } else { &z0 };
                    pane(s, vec![json!([start, bottom]), json!([end, bottom]), json!([end, head]), json!([start, head])], centre);
                    bottom = z1.clone();
                }
                if row == rows {
                    break;
                }
                if fan && (col == 1 || col == columns) {
                    let edge = |z: &str| {
                        let t = format!("(({z} - Shoulder) / {rise})");
                        format!("{radius} * sqrt(max(0, 1 - {t} * {t}))")
                    };
                    let left = |z: &str| if col == 1 { format!("-{}", edge(z)) } else { start.clone() };
                    let right = |z: &str| if col == columns { edge(z) } else { end.clone() };
                    let mid = format!("({axis})");
                    let mut bar = vec![json!([left(&z0), z0]), json!([right(&z0), z0])];
                    if col == columns {
                        bar.push(json!([right(&mid), mid]));
                    }
                    bar.extend([json!([right(&z1), z1]), json!([left(&z1), z1])]);
                    if col == 1 {
                        bar.push(json!([left(&mid), mid]));
                    }
                    s.forms.push(json!({"plane":"xz","profile":bar,"from":from,"to":to,"material":SASH}));
                } else {
                    s.block([&start, &end], [&z0, &z1], [&from, &to], SASH);
                }
            }
            start = format!("{axis} + Bar / 2");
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
        || !(1..=12).contains(&columns)
        || !(1..=12).contains(&rows)
        || !(0. < rebate && rebate < frame && 0. < stop && stop < depth)
        || !(0. < sash && thickness >= stop && bar > 0. && bar_depth > 0.)
        || w <= 2. * inset
        || spring <= inset
        || h - spring <= inset
        || (w - 2. * frame) / columns as f64 <= bar + inset - frame
        || (upper - frame) / rows as f64 <= bar + inset - frame
        || (!transom && upper - (upper - frame) / rows as f64 + bar / 2. > spring)
        || (transom && (rail <= rebate || p.get("imullionstyle_02") != 2.))
    {
        return false;
    }
    let top_cols = p.get("vgn_02") as usize;
    let top_rows = p.get("hgn_02") as usize;
    if transom {
        if !(1..=12).contains(&top_cols)
            || !(1..=6).contains(&top_rows)
            || 2 * columns * rows + top_cols * top_rows + 12 > crate::object::MAX_FORMS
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
    s.dims["Measure Glass Volume"] = json!(false);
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
