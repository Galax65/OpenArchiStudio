//! A bent lever sweeps a circular profile on each side of the door.
//! The backplate and lever follow the latch edge, including the rebate.
use super::*;

pub(super) fn add(s: &mut Shape, p: &Params, finish: &str) {
    if p.get("idoorpaneltype") != 1. {
        return;
    }
    let second = p.get("gs_handle_type_m") == 0. && p.get("gs_handle_type2_m") != 0.;
    let i = usize::from(second);
    let Some(panel) = p.panels.get(i) else { return };
    let (keys, offset, height) = if second {
        (["gs_handle_type2_m", "gs_handle_type2_out_m"], p.get("gs_han_pos2"), p.get("gs_han_height2"))
    } else {
        (["gs_handle_type_m", "gs_handle_type_out_m"], p.get("gs_han_pos"), p.get("gs_han_height"))
    };
    let kind = p.get(keys[0]);
    let segments = p.get("res") as usize;
    if p.panels.len() > 2
        || (p.panels.len() == 2 && !second && p.get("gs_handle_type2_m") != 0.)
        || (p.has(keys[1]) && kind != p.get(keys[1]))
        || !(8..=64).contains(&segments)
        || !(matches!(kind, 18. | 20.)
            && panel[2] == 1.
            && matches!(panel[3], 1. | 2. | 3.)
            && offset >= 25.
            && height >= 125.
            && height + 30. <= p.get("ac_leaf_height")
            && p.get("ac_leaf_width") * panel[1] > (offset + 110.) * p.panels.iter().map(|r| r[1]).sum::<f64>())
    {
        return;
    }
    for (name, value) in [
        ("HandleOffset", offset),
        ("HandleHeight", height),
        ("HandleRadius", 7.),
        ("HandleLength", 110.),
        ("HandleBend", 19.),
        ("HandleDepth", 50.),
        ("PlateDepth", 5.),
    ] {
        s.dims[name] = json!(value);
    }
    s.dims["HandleFinish"] = json!(finish);
    let jamb = if s.dims.get("Rebate").is_some() { "Frame - Rebate" } else { "Frame" };
    let (at, direction) = if p.panels.len() == 2 {
        let middle = format!("{L} + ({jamb}) + (Width - 2 * ({jamb})) * RatioLeaf1");
        if second { (format!("{middle} + HandleOffset"), "+") } else { (format!("{middle} - HandleOffset"), "-") }
    } else if panel[3] == 3. {
        (format!("{L} + ({jamb}) + HandleOffset"), "+")
    } else {
        (format!("{R} - ({jamb}) - HandleOffset"), "-")
    };
    let profile = if segments == crate::object::sketch::SEGMENTS {
        json!([{"centre":[0,"HandleHeight"],"radius":"HandleRadius"}])
    } else {
        let ring: Vec<_> = (0..segments)
            .map(|k| {
                let (sin, cos) = (k as f64 * std::f64::consts::TAU / segments as f64).sin_cos();
                [format!("HandleRadius * ({cos:.12})"), format!("HandleHeight + HandleRadius * ({sin:.12})")]
            })
            .collect();
        Value::Array((0..segments).map(|i| json!({"start":ring[i],"end":ring[(i+1)%segments]})).collect())
    };
    let first = s.forms.len();
    for (face, side) in [(BACK, "-"), ("FrameFace - Depth + Leaf", "+")] {
        let start = format!("{face} {side} PlateDepth");
        let (from, to) = if side == "+" { (face, start.as_str()) } else { (start.as_str(), face) };

        if kind == 18. {
            s.forms.push(json!({"plane":"xz","sketch":[{"centre":[at,"HandleHeight"],"radius":25}],
                "circle_segments":segments,"from":from,"to":to,"material":"HandleFinish"}));
        } else {
            let mut sketch = Vec::new();
            for (w, lo, hi) in [(25, 125, 30), (6, 113, -87)] {
                let x = format!("{at} - {w}");
                let y = format!("{at} + {w}");
                let bottom = format!("HandleHeight - {lo}");
                let top = format!("HandleHeight + ({hi})");
                let path = [[&x, &bottom], [&y, &bottom], [&y, &top], [&x, &top]];
                for i in 0..4 {
                    sketch.push(json!({"start":path[i],"end":path[(i+1)%4]}));
                }
            }
            s.forms.push(json!({"plane":"xz","sketch":sketch,"from":from,"to":to,"material":"HandleFinish"}));
        }
        let mut path = vec![[at.clone(), start.clone()]];
        // Three equal chords turn the grip through a quarter turn.
        for i in 0..=3 {
            let (sin, cos) = (i as f64 * std::f64::consts::FRAC_PI_6).sin_cos();
            path.push([
                format!("{at} {direction} HandleBend * {:.12}", 1. - cos),
                format!("{start} {side} (HandleDepth - HandleBend * {:.12})", 1. - sin),
            ]);
        }
        path.push([format!("{at} {direction} HandleLength"), format!("{start} {side} HandleDepth")]);
        let sketch: Vec<_> = path.windows(2).map(|p| json!({"start":p[0],"end":p[1]})).collect();
        s.forms.push(json!({"sketch":sketch,"sweep":{"profile":profile},"material":"HandleFinish"}));
    }
    // A closed handle must not float in the opening when the swing
    // symbol replaces the closed leaf on plan.
    for form in &mut s.forms[first..] {
        form["visibility"] = json!({"plan":false});
    }
}
