//! Single rebated casement with a lined exterior reveal and a mitred surround.
use super::*;

pub(super) fn build(s: &mut Shape, p: &Params, frame: f64, depth: f64, sash: &str, trim: &str) -> Option<()> {
    if p.panels.len() != 1
        || p.panels[0][0] <= 0.
        || p.panels[0][1] <= 0.
        || p.get("gs_ipanesconfig") != 1.
        || p.get("imullionstyle_01") != 1.
        || p.get("gs_trim_inside") != 0.
        || [
            "gs_trim_outside",
            "gs_trimtype_out_int",
            "icasingheadtypeout",
            "bcasingbottomoutside",
            "gs_trim_show_cover_out",
            "gs_trim_outside_uniform",
        ]
        .iter()
        .any(|key| p.get(key) != 1.)
        || ["gs_frame_width_left", "gs_frame_width_upper", "gs_frame_width_lower"].iter().any(|key| p.get(key) != frame)
        || s.dims.get("BackReveal")?.as_f64()? <= 0.
    {
        return None;
    }
    let (rebate, stop) = (p.get("gs_rebate_width"), p.get("gs_rebate_depth"));
    let (rim, leaf) = (p.get("gs_sash_width"), p.get("gs_sash_thk"));
    let glass = p.get("gs_glass_thk");
    let (casing, thickness) = (p.get("gs_trim_width_out"), p.get("gs_trim_thk_out"));
    if !(rebate > 0.
        && rebate < frame
        && stop > 0.
        && stop < depth
        && rim > 0.
        && glass > 0.
        && leaf >= glass
        && casing > 0.
        && thickness > 0.
        && p.get("a").min(p.get("b")) > 2. * (frame - rebate + rim))
    {
        return None;
    }
    for (name, value) in [
        ("Rebate", rebate),
        ("RebateDepth", stop),
        ("Sash", rim),
        ("SashDepth", leaf),
        ("Glass", glass),
        ("Casing", casing),
        ("Trim", thickness),
    ] {
        s.dims[name] = json!(value);
    }
    s.dims["Measure Glass Volume"] = json!(false);
    s.dims["TrimFinish"] = json!(trim);
    s.dims["SashFinish"] = json!(sash);
    let left = "-Width / 2 + Frame - Rebate";
    let right = "Width / 2 - Frame + Rebate";
    let foot = "Frame - Rebate";
    let head = "Height - Frame + Rebate";
    let light = [[left, foot], [right, foot], [right, head], [left, head]];
    // One continuous reveal lining. Cut it before adding the frame.
    s.block([L, R], ["0", "Height"], ["-Wall Thickness / 2", BACK], "TrimFinish");
    s.forms.push(json!({"plane":"xz","void":true,"cuts":"forms","profile":light,
        "from":"-Wall Thickness / 2 - 1","to":"FrameFace - Depth + 1"}));
    let outer = [
        ["-Width / 2 - Casing", "-Casing"],
        ["Width / 2 + Casing", "-Casing"],
        ["Width / 2 + Casing", "Height + Casing"],
        ["-Width / 2 - Casing", "Height + Casing"],
    ];
    for i in 0..4 {
        let j = (i + 1) % 4;
        s.forms.push(json!({"plane":"xz","profile":[outer[i],outer[j],light[j],light[i]],
            "from":"-Wall Thickness / 2 - Trim","to":"-Wall Thickness / 2","material":"TrimFinish"}));
    }

    frame_rails(s, "Frame");
    let seat = "FrameFace - RebateDepth";
    s.forms.push(json!({"plane":"xz","void":true,"cuts":"forms","profile":light,"from":seat,"to":"FrameFace + 1"}));
    let span = [seat, "FrameFace - RebateDepth + SashDepth"];
    let a = "-Width / 2 + Frame - Rebate + Sash";
    let b = "Width / 2 - Frame + Rebate - Sash";
    let c = "Frame - Rebate + Sash";
    let d = "Height - Frame + Rebate - Sash";
    for edge in [[left, a], [b, right]] {
        s.block(edge, [c, d], span, "SashFinish");
    }
    for edge in [[foot, c], [d, head]] {
        s.block([left, right], edge, span, "SashFinish");
    }
    s.block(
        [a, b],
        [c, d],
        ["FrameFace - RebateDepth + (SashDepth - Glass) / 2", "FrameFace - RebateDepth + (SashDepth + Glass) / 2"],
        PANEL,
    );
    Some(())
}
