//! A rebated transom and three-field leaves. The head rail is part of
//! the jamb assembly and shares the rebate cut with both uprights.
use super::*;

pub(super) fn configure(s: &mut Shape, p: &Params, frame: f64, leaf: f64, rebate: f64) -> bool {
    if p.get("idoorpaneltype") != 52.
        || p.get("gs_door_transom") != 1.
        || p.get("imullionstyle_02") != 2.
        || p.get("gs_frame_style_m") != 3.
        || s.dims["TransomHeight"].is_null()
        || s.dims["Glazing"].is_null()
        || rebate <= 0.
    {
        return false;
    }
    let h = p.get("gs_transom_height") - frame - p.get("ifc_transomthickness");
    let (nx, ny) = (p.get("vgn_02"), p.get("hgn_02"));
    let (bar, gauge) = (p.get("gw"), p.get("gth"));
    let inset = p.get("gs_sidelight_rebate_depth");
    if ![nx, ny].into_iter().all(|n| n.fract() == 0. && (1. ..=16.).contains(&n))
        || (2. * nx * ny) as usize + 8 * p.panels.len() + 8 > crate::object::MAX_FORMS
        || !(bar > 0. && gauge > 0. && inset > gauge.max(p.get("gs_glass_thk")) / 2.)
        || p.get("a") <= 2. * frame + (nx - 1.) * bar
        || h <= (ny - 1.) * bar
        || p.get("ifc_transomthickness") <= rebate
        || (p.get("gs_rebate_depth_3d") - leaf).abs() > 0.001
    {
        return false;
    }
    if let Some(dims) = s.dims.as_object_mut() {
        dims.remove("Rail");
    }
    s.dims["Measure Glass Volume"] = json!(false);
    for (name, value) in [
        ("TransomRail", p.get("ifc_transomthickness")),
        ("LightInset", inset),
        ("BarWidth", bar),
        ("BarDepth", gauge),
        ("RatioStile", 1. / 6.),
        ("RatioBottomRail", 1. / 8.),
        ("RatioRail", 1. / 16.),
        ("RatioPitch", 2. / 7.),
        ("RatioPanelDepth", 1. / 3.),
    ] {
        s.dims[name] = json!(value);
    }
    let bottom = "Height - TransomHeight";
    let sill = "Height - TransomHeight + TransomRail";
    s.block([A, B], [bottom, sill], DEPTH, FRAME);
    let centre = "FrameFace - LightInset";
    let bars = ["FrameFace - LightInset - BarDepth / 2", "FrameFace - LightInset + BarDepth / 2"];
    let glass = [format!("{centre} - Glass / 2"), format!("{centre} + Glass / 2")];
    let x = |k| format!("{A} + (Width - 2 * Frame + BarWidth) * {k} / {nx}");
    let z = |k| format!("{sill} + (TransomHeight - Frame - TransomRail + BarWidth) * {k} / {ny}");
    for i in 0..nx as usize {
        let left = x(i);
        let right = format!("{} - BarWidth", x(i + 1));
        if i > 0 {
            s.block([&format!("{left} - BarWidth"), &left], [sill, TOP], bars, FRAME);
        }
        for j in 0..ny as usize {
            let from = z(j);
            let to = format!("{} - BarWidth", z(j + 1));
            if j > 0 {
                s.block([&left, &right], [&format!("{from} - BarWidth"), &from], bars, FRAME);
            }
            s.block([&left, &right], [&from, &to], [&glass[0], &glass[1]], "Glazing");
        }
    }
    true
}

pub(super) fn leaf(s: &mut Shape, [l, r]: [&str; 2], top: &str, depth: [&str; 2]) {
    let side = format!("(({r}) - ({l})) * RatioStile");
    let left = format!("{l} + {side}");
    let right = format!("{r} - {side}");
    let field = [left.as_str(), right.as_str()];
    s.block([l, &left], ["0", top], depth, PANEL);
    s.block([&right, r], ["0", top], depth, PANEL);
    let base = format!("({top}) * RatioBottomRail");
    s.block(field, ["0", &base], depth, PANEL);
    let inset = ["FrameFace - Depth + Leaf * (1 - RatioPanelDepth) / 2", "FrameFace - Depth + Leaf * (1 + RatioPanelDepth) / 2"];
    let mut lower = base;
    for i in (0..3).rev() {
        let upper = format!("({top}) * (1 - {i} * RatioPitch)");
        let under = format!("{upper} - ({top}) * RatioRail");
        s.block(field, [&under, &upper], depth, PANEL);
        s.block(field, [&lower, &under], inset, PANEL);
        lower = upper;
    }
}
