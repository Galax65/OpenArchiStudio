//! A segmental door. All rails, linings and jambs follow concentric
//! circular heads, with each profile ending on its own upright.
use super::*;

struct Head {
    radius: f64,
    width: f64,
    resolution: f64,
}

impl Head {
    // The pair of equal arcs meet at the crown. Each arc has an integral
    // number of chords selected from the library resolution at import.
    fn arc(&self, inset: &str, mm: f64) -> Vec<Value> {
        let angle = ((self.width * 0.5 - mm) / (self.radius - mm)).asin();
        let steps = (angle * self.resolution / std::f64::consts::TAU).round().clamp(1., 64.) as i32;
        let r = format!("(CrownRadius - ({inset}))");
        let half = format!("(Width / 2 - ({inset}))");
        (-steps..=steps)
            .map(|i| {
                if i.abs() == steps {
                    let x = if i < 0 { format!("-{half}") } else { half.clone() };
                    return json!([x, format!("CrownCentre + sqrt({r} * {r} - {half} * {half})")]);
                }
                if i == 0 {
                    return json!(["0", format!("Height - ({inset})")]);
                }
                let a = format!("asin({half} / {r}) * ({i}) / {steps}");
                json!([format!("{r} * sin({a})"), format!("CrownCentre + {r} * cos({a})")])
            })
            .collect()
    }
}

fn member(s: &mut Shape, profile: &[Value], [from, to]: [&str; 2], finish: &str) {
    s.forms.push(json!({"plane":"xz", "profile":profile, "from":from,"to":to,"material":finish}));
}

fn surround(s: &mut Shape, outer: &[Value], inner: &[Value], depth: [&str; 2], mat: &str) {
    let edge = |i: usize, j: usize| {
        let (p, q) = (&outer[i], &inner[j]);
        vec![json!([p[0], 0]), p.clone(), q.clone(), json!([q[0], 0])]
    };
    member(s, &edge(0, 0), depth, mat);
    member(s, &edge(outer.len() - 1, inner.len() - 1), depth, mat);
    let rim: Vec<_> = outer.iter().chain(inner.iter().rev()).cloned().collect();
    member(s, &rim, depth, mat);
}

pub(super) fn build(s: &mut Shape, p: &Params, finish: &str, [w, h, frame, depth]: [f64; 4]) -> bool {
    let rise = h - p.get("gs_shoulder_h");
    let stile = p.get("gs_fw_side");
    let count = p.get("gs_ver_gnum");
    let bar = p.get("gs_grid_w");
    let base = p.get("gs_fw_lower");
    let strip = p.get("gs_trim_width_out");
    let casing = p.get("gs_tw_right_out");
    let back = s.dims.get("BackReveal").is_some();
    if p.get("idoorpaneltype") != 47.
        || p.get("gs_hor_gnum") != 1.
        || p.panels.len() != 1
        || p.get("gs_frame_style_m") != 1.
        || (depth - p.get("gs_leaf_thk")).abs() > 0.001
        || !(0. < rise && rise < w * 0.5 && stile > 0. && base > 0. && bar > 0.)
        || !(2. ..=64.).contains(&count)
        || count.fract() != 0.
        || w - 2. * (frame + stile) <= (count - 1.) * bar
        || p.get("gs_trim_outside") != 1.
        || p.get("gs_trim_inside") != 0.
        || p.get("gs_trim_outside_uniform") != 1.
        || p.get("gs_trim_show_cover_out") != 1.
        || p.get("gs_trim_offs_out") != strip
        || strip <= 0.
        || casing <= 0.
        || p.get("res") < 4.
        || s.dims[if back { "BackReveal" } else { "Reveal" }].as_f64().unwrap_or_default() <= 0.
        || p.get("gs_trim_thk_out") <= 0.
        || p.get("gs_grid_thk") <= 0.
        || p.get("gs_glass_thk") <= 0.
    {
        return false;
    }
    let head = Head { radius: (w * w * 0.25 + rise * rise) / (2. * rise), width: w, resolution: p.get("res") };
    for (name, value) in [
        ("Stile", stile),
        ("BottomRail", base),
        ("BarWidth", bar),
        ("BarDepth", p.get("gs_grid_thk")),
        ("PaneCount", count),
        ("Casing", casing),
        ("Lining", strip),
        ("Trim", p.get("gs_trim_thk_out")),
    ] {
        s.dims[name] = json!(value);
    }
    s.dims["CasingFinish"] = json!(finish);
    s.formulas.extend([
        ("CrownRise", "length", "Height - Shoulder"),
        ("CrownRadius", "length", "(Width * Width / 4 + CrownRise * CrownRise) / (2 * CrownRise)"),
        ("CrownCentre", "length", "Height - CrownRadius"),
        ("LightHalfWidth", "length", "Width / 2 - Frame - Stile"),
        ("LightPitch", "length", "(2 * LightHalfWidth + BarWidth) / PaneCount"),
    ]);

    let edge = head.arc("0", 0.);
    let jamb = head.arc("Frame", frame);
    let rim = head.arc("Frame + Stile", frame + stile);
    let mut hole = edge.clone();
    hole.extend([json!([R, 0]), json!([L, 0])]);
    s.forms.push(json!({"plane":"xz", "void":true,"cuts":"host","profile":hole,
        "from":"-Wall Thickness / 2 - 1","to":"Wall Thickness / 2 + 1"}));
    let (lining, trim) = if back {
        (["-Wall Thickness / 2", BACK], ["-Wall Thickness / 2 - Trim", "-Wall Thickness / 2"])
    } else {
        ([FACE, "Wall Thickness / 2"], ["Wall Thickness / 2", "Wall Thickness / 2 + Trim"])
    };
    surround(s, &edge, &head.arc("Lining", strip), lining, "CasingFinish");
    surround(s, &head.arc("-Casing", -casing), &edge, trim, "CasingFinish");
    surround(s, &edge, &jamb, DEPTH, FRAME);
    let mut door = jamb;
    door.extend([json!([B, "BottomRail"]), json!(["LightHalfWidth", "BottomRail"])]);
    door.extend(rim.iter().rev().cloned());
    door.extend([json!(["-LightHalfWidth", "BottomRail"]), json!([A, "BottomRail"])]);
    member(s, &door, DEPTH, PANEL);
    s.block([A, B], ["0", "BottomRail"], DEPTH, PANEL);
    let mut field = rim;
    field.extend([json!(["LightHalfWidth", "BottomRail"]), json!(["-LightHalfWidth", "BottomRail"])]);
    for (count, left, right, thickness, mat) in [
        ("PaneCount", "-LightHalfWidth", "-LightHalfWidth + LightPitch - BarWidth", "Glass", "Glazing"),
        ("PaneCount - 1", "-LightHalfWidth + LightPitch - BarWidth", "-LightHalfWidth + LightPitch", "BarDepth", PANEL),
    ] {
        s.forms.push(json!({"plane":"xz","profile":field,"material":mat,
            "profile_bounds":[left,"BottomRail",right,"Height"],
            "bounds_array":[count,"LightPitch",0],
            "from":format!("FrameFace - Depth / 2 - {thickness} / 2"),
            "to":format!("FrameFace - Depth / 2 + {thickness} / 2")}));
    }
    true
}
