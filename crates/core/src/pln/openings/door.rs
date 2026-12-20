//! Rectangular door frames, divided leaves and mitred reveal boards.
use super::*;

pub(super) fn frame(s: &mut Shape, [l, r]: [&str; 2], [a, b]: [&str; 2], top: &str, head: &str, y: [&str; 2]) {
    for edge in [[l, a], [b, r]] {
        s.block(edge, ["0", head], y, FRAME);
    }
    s.block([l, r], [head, top], y, FRAME);
}

/// The uniform splay widens the outside of all three members. The clear
/// opening stays square so the hinge and leaf widths remain unchanged.
pub(super) fn splayed(s: &mut Shape, p: &Params, frame: f64) -> bool {
    let angle = p.get("gs_reveal_right_angle");
    if p.get("gs_frame_style_m") != 1.
        || p.get("gs_reveal_type_int") != 5.
        || p.get("gs_reveal_uniform") != 1.
        || p.get("gs_reveal_type_bottom_int") != 2.
        || p.get("gs_reveal_right") != frame
        || !(angle > 0. && angle < 85.)
    {
        return false;
    }
    s.dims["RatioSplay"] = json!(angle.to_radians().tan());
    let left = "-Width / 2 - Depth * RatioSplay";
    let right = "Width / 2 + Depth * RatioSplay";
    let top = "Height + Depth * RatioSplay";
    for (a, b, x, y, z, h, end) in
        [(left, A, L, A, "0", TOP, TOP), (B, right, B, R, "0", TOP, TOP), (left, right, L, R, TOP, top, "Height")]
    {
        let sketch = |l, r, t| {
            let corners = [[l, z], [r, z], [r, t], [l, t]];
            (0..4).map(|i| json!({"start":corners[i],"end":corners[(i+1)%4]})).collect::<Vec<_>>()
        };
        // The XZ datum faces -Y. A blend starts at FrameFace and ends
        // at the wider edge, on the same side as the leaf.
        s.forms.push(json!({"plane":"xz","sketch":sketch(x,y,end),"top":sketch(a,b,h),
            "from":BACK,"to":FACE,"material":FRAME}));
    }
    true
}

/// On a frameless swing door with patch fittings, the nominal leaf covers
/// both cheeks of the fittings. The panel setting takes material off the
/// two sides of the pane. At full relief the pane is one open surface.
pub(super) fn patch_fittings(s: &mut Shape, p: &Params, width: f64, height: f64, leaf: f64, finish: &str) {
    let relief = p.get("gs_glass_thk");
    let seat = p.get("gs_rebate_depth_3d");
    let total: f64 = p.panels.iter().map(|r| r[1]).sum();
    let (w, h) = (200., 80.);
    if p.get("idoorpaneltype") != 38.
        || p.get("gs_leaf_center") != 1.
        || seat < leaf
        || !(relief > 0. && relief <= leaf && height >= 2. * h)
        || !p.panels.iter().all(|r| r[0] == leaf && r[1] * width >= w * total && r[2] == 1. && matches!(r[3], 1. | 3.))
    {
        return;
    }
    s.dims["Glass"] = json!(leaf - relief);
    // The opening depth includes the projecting trim. A centred leaf
    // sits halfway across the seat, independent of the wall thickness.
    s.dims["SeatDepth"] = json!(seat);
    s.dims["PatchWidth"] = json!(w);
    s.dims["PatchHeight"] = json!(h);
    s.dims["PatchFinish"] = json!(finish);
}

pub(super) const GLASS_AXIS: &str = "FrameFace - SeatDepth / 2";

pub(super) fn glass_leaf(s: &mut Shape, [left, right]: [&str; 2], hinge_right: bool) {
    let mid = GLASS_AXIS;
    s.forms.push(json!({"plane":"xz", "profile":[[left,0],[right,0],[right,"Height"],[left,"Height"]],
        "from":format!("{mid} - Glass / 2"),"to":format!("{mid} + Glass / 2"),"allow_surface":true,"material":PANEL}));
    let inner = if hinge_right { format!("{right} - PatchWidth") } else { format!("{left} + PatchWidth") };
    let x = if hinge_right { [inner.as_str(), right] } else { [left, inner.as_str()] };
    let (front, back) = (format!("{mid} + Leaf / 2"), format!("{mid} - Leaf / 2"));
    for z in [["0", "PatchHeight"], ["Height - PatchHeight", "Height"]] {
        for y in [[back.as_str(), mid], [mid, front.as_str()]] {
            s.block(x, z, y, "PatchFinish");
        }
    }
}

/// In a panel with horizontal rails the grid count describes lights,
/// including both end lights. Leave unsupported patterns on the basic leaf.
pub(super) fn glazing(s: &mut Shape, p: &Params, frame: f64, finish: &str) -> Option<usize> {
    // A fully glazed storefront leaf uses a uniform stile and two
    // independently dimensioned rails. Its takeoff includes glass volume.
    if p.get("idoorpaneltype") == 39. && !s.dims["Glazing"].is_null() && s.dims["TransomHeight"].is_null() {
        let side = p.get("leafframewidth");
        let foot = p.get("gs_fw_lower");
        let head = p.get("gs_fw_upper");
        let total: f64 = p.panels.iter().map(|r| r[1]).sum();
        if side > 0.
            && foot > 0.
            && head > 0.
            && p.get("b") > frame + foot + head
            && p.get("gs_glass_thk") > 0.
            && p.panels.iter().all(|r| r[0] >= p.get("gs_glass_thk") && (p.get("a") - 2. * frame) * r[1] > 2. * side * total)
        {
            s.dims["Stile"] = json!(side);
            s.dims["BottomRail"] = json!(foot);
            s.dims["TopRail"] = json!(head);
            s.dims.as_object_mut()?.remove("Rail");
            return Some(1);
        }
    }
    let rows = p.get("gs_hor_gnum") as usize;
    let (side, foot, head) = (p.get("gs_fw_side"), p.get("gs_fw_lower"), p.get("gs_fw_upper"));
    let (bar, gauge, glass) = (p.get("gs_grid_w"), p.get("gs_grid_thk"), p.get("gs_glass_thk"));
    let width = p.get("a") - 2. * frame;
    let total: f64 = p.panels.iter().map(|r| r[1]).sum();
    if p.get("idoorpaneltype") != 47.
        || p.get("gs_frame_style_m") != 1.
        || p.get("gs_ver_gnum") != 1.
        || !s.dims["TransomHeight"].is_null()
        || s.dims["Glazing"].is_null()
        || !(1..=32).contains(&rows)
        || (2 * rows + 3) * p.panels.len() + 15 > crate::object::MAX_FORMS
        || !(side > 0. && foot > 0. && head > 0. && bar > 0. && glass > 0. && glass <= gauge)
        || p.get("b") <= frame + head + foot + bar * (rows - 1) as f64
        || p.panels.iter().any(|r| r[0] < gauge || width * r[1] <= 2. * side * total)
    {
        return None;
    }
    for (name, value) in [("Stile", side), ("BottomRail", foot), ("TopRail", head), ("Rail", bar), ("RailDepth", gauge)] {
        s.dims[name] = json!(value);
    }
    s.dims["RailFinish"] = json!(finish);
    s.dims["Measure Glass Volume"] = json!(false);
    Some(rows)
}

pub(super) fn lights(s: &mut Shape, [l, r]: [&str; 2], head: &str, leaf: [&str; 2], rows: usize) {
    let (a, b, t) = (format!("{l} + Stile"), format!("{r} - Stile"), format!("{head} - TopRail"));
    for edge in [[l, a.as_str()], [b.as_str(), r]] {
        s.block(edge, ["BottomRail", &t], leaf, PANEL);
    }
    s.block([l, r], ["0", "BottomRail"], leaf, PANEL);
    s.block([l, r], [&t, head], leaf, PANEL);
    let divisions = divided::divisions("BottomRail", &t, "Rail", rows);
    for [lo, hi] in &divisions.bars {
        s.block(
            [&a, &b],
            [lo, hi],
            ["FrameFace - Depth + (Leaf - RailDepth) / 2", "FrameFace - Depth + (Leaf + RailDepth) / 2"],
            "RailFinish",
        );
    }
    for [lo, hi] in &divisions.panes {
        s.block([&a, &b], [lo, hi], ["FrameFace - Depth + (Leaf - Glass) / 2", "FrameFace - Depth + (Leaf + Glass) / 2"], "Glazing");
    }
}

/// A lining fills the gap from the edge of the frame to the wall face.
/// Either side can disappear when the wall thickness or the reveal changes.
pub(super) fn casing(s: &mut Shape, p: &Params, outside: &str, inside: &str) -> bool {
    if [
        "gs_trim_outside",
        "gs_trim_inside",
        "gs_trimtype_out_int",
        "gs_trimtype_in_int",
        "icasingheadtypeout",
        "gs_trim_show_cover_out",
        "gs_trim_show_cover_in",
        "gs_trim_outside_uniform",
        "gs_trim_inside_uniform",
    ]
    .iter()
    .any(|k| p.get(k) != 1.)
    {
        return false;
    }
    let mut dims = Vec::new();
    for (name, key) in [("Lining", "gs_trim_width"), ("Casing", "gs_tw_right"), ("Trim", "gs_trim_thk"), ("Overlap", "gs_trim_offs")] {
        let v = p.get(&format!("{key}_out"));
        if v != p.get(&format!("{key}_in")) || v < 0. || (v == 0. && matches!(name, "Lining" | "Casing")) {
            return false;
        }
        dims.push((name, v));
    }
    for (name, v) in dims {
        s.dims[name] = json!(v);
    }
    s.dims["OuterFinish"] = json!(outside);
    s.dims["InnerFinish"] = json!(inside);
    let board = ["-Width / 2 + Lining", "Width / 2 - Lining", "Height - Lining"];
    let edge = ["-Width / 2 + Lining - Overlap", "Width / 2 - Lining + Overlap", "Height - Lining + Overlap"];
    let rim = [format!("{} - Casing", edge[0]), format!("{} + Casing", edge[1]), format!("{} + Casing", edge[2])];
    for (mat, lining, cover) in [
        ("OuterFinish", ["-Wall Thickness / 2", BACK], ["-Wall Thickness / 2 - Trim", "-Wall Thickness / 2"]),
        ("InnerFinish", [FACE, "Wall Thickness / 2"], ["Wall Thickness / 2", "Wall Thickness / 2 + Trim"]),
    ] {
        mitres(s, [L, R, "Height"], board, lining, mat);
        mitres(s, [&rim[0], &rim[1], &rim[2]], edge, cover, mat);
    }
    true
}

fn mitres(s: &mut Shape, [l, r, t]: [&str; 3], [a, b, c]: [&str; 3], [from, to]: [&str; 2], finish: &str) {
    let visible = format!("({to}) > ({from})");
    for profile in [[[l, "0"], [a, "0"], [a, c], [l, t]], [[b, "0"], [r, "0"], [r, t], [b, c]], [[a, c], [b, c], [r, t], [l, t]]] {
        s.forms.push(json!({"plane":"xz","profile":profile,"from":from,"to":to,"visible":visible,"material":finish}));
    }
}
