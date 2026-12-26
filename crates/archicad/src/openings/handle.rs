//! A lever sweeps a circular profile on each side of the door. Its
//! plates follow the latch edge, including the rebate.
use super::*;

pub(super) fn add(s: &mut Shape, p: &Params, finish: &str) {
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
    let returned = kind == 13.;
    if p.get("idoorpaneltype") != 1. && !(returned && p.get("idoorpaneltype") == 39.) {
        return;
    }
    if p.panels.len() > 2
        || (p.panels.len() == 2 && !second && p.get("gs_handle_type2_m") != 0.)
        || (p.has(keys[1]) && kind != p.get(keys[1]))
        || !(8..=64).contains(&segments)
        || !(matches!(kind, 13. | 18. | 20.)
            && panel[2] == 1.
            && matches!(panel[3], 1. | 2. | 3.)
            && offset >= 25.
            && height >= 125.
            && height + 30. <= p.get("ac_leaf_height")
            && p.get("ac_leaf_width") * panel[1] > (offset + 110.) * p.panels.iter().map(|r| r[1]).sum::<f64>())
    {
        return;
    }
    let (radius, bend, depth, plate) = if returned { (10., 15., 45., 10.) } else { (7., 19., 50., 5.) };
    for (name, value) in [
        ("HandleOffset", offset),
        ("HandleHeight", height),
        ("HandleRadius", radius),
        ("HandleLength", 110.),
        ("HandleBend", bend),
        ("HandleDepth", depth),
        ("PlateDepth", plate),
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
    let facets = if returned { 8 } else { segments };
    let profile = if facets == openarchistudio_core::object::sketch::SEGMENTS {
        json!([{"centre":[0,"HandleHeight"],"radius":"HandleRadius"}])
    } else {
        let ring: Vec<_> = (0..facets)
            .map(|k| {
                let (sin, cos) = (k as f64 * std::f64::consts::TAU / facets as f64).sin_cos();
                [format!("HandleRadius * ({cos:.12})"), format!("HandleHeight + HandleRadius * ({sin:.12})")]
            })
            .collect();
        Value::Array((0..facets).map(|i| json!({"start":ring[i],"end":ring[(i+1)%facets]})).collect())
    };
    if returned {
        s.dims["LockOffset"] = json!(100.);
        s.dims["PlateRadius"] = json!(27.);
        s.dims["PlateGauge"] = json!(1.);
    }
    let first = s.forms.len();
    for (face, side) in [(BACK, "-"), ("FrameFace - Depth + Leaf", "+")] {
        let start = format!("{face} {side} PlateDepth");
        let (from, to) = if side == "+" { (face, start.as_str()) } else { (start.as_str(), face) };

        if returned {
            s.forms.push(json!({"plane":"xz","sketch":[{"centre":[at,"HandleHeight"],"radius":"PlateRadius"}],
                "circle_segments":segments,"from":from,"to":to,"material":"HandleFinish"}));
            escutcheon(s, &at, face, &start, side, segments);
            s.forms.push(return_lever(&at, direction, &start, side, &profile));
            continue;
        }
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

/// The lock escutcheon is a pressed cup. Cut the recess from the back
/// as far as the face sheet, then punch the keyhole through that sheet.
fn escutcheon(s: &mut Shape, at: &str, face: &str, outside: &str, side: &str, segments: usize) {
    let z = "HandleHeight - LockOffset";
    let ends = |a: &str, b: &str| if side == "+" { [a.to_string(), b.to_string()] } else { [b.to_string(), a.to_string()] };
    let [from, to] = ends(face, outside);
    s.forms.push(json!({"plane":"xz","sketch":[{"centre":[at,z],"radius":"PlateRadius"}],
        "circle_segments":segments,"from":from,"to":to,"material":"HandleFinish"}));
    let [from, to] = ends(face, &format!("{outside} {side} (-PlateGauge)"));
    s.forms.push(json!({"plane":"xz","void":true,"cuts":"forms","sketch":[{"centre":[at,z],"radius":"PlateRadius - PlateGauge"}],
        "circle_segments":segments,"from":from,"to":to}));
    let mut hole = Vec::new();
    let mut point = |x: f64, y: f64| hole.push([format!("{at} + ({x:.10})"), format!("{z} + ({y:.10})")]);
    // A round head intersects the two straight sides of a 10 mm slot.
    let radius = 7.5;
    let half = 5.;
    let angle = f64::acos(half / radius);
    let centre = 17.5 - radius;
    for i in 0..=6 {
        let (sin, cos) = ((std::f64::consts::PI + 2. * angle) * i as f64 / 6. - angle).sin_cos();
        point(radius * cos, centre + radius * sin);
    }
    for i in 0..=4 {
        let (sin, cos) = (std::f64::consts::FRAC_PI_4 * i as f64).sin_cos();
        point(-half * cos, -12.5 - half * sin);
    }
    let [from, to] = ends(face, &format!("{outside} {side} 1"));
    s.forms.push(json!({"plane":"xz","void":true,"cuts":"forms","profile":hole,"from":from,"to":to}));
}

/// A return lever has an open neck on the rose and a capped free end.
/// Its section is an octagon and both bends use four chords.
fn return_lever(at: &str, direction: &str, start: &str, side: &str, profile: &Value) -> Value {
    let point = |angle: f64, far: bool| {
        let (sin, cos) = angle.sin_cos();
        let delta = format!("HandleBend * {:.12}", 1. - cos);
        let x = if far { format!("{at} {direction} (HandleLength - {delta})") } else { format!("{at} {direction} {delta}") };
        [x, format!("{start} {side} (HandleDepth - HandleBend * {:.12})", 1. - sin)]
    };
    let mut path = vec![[at.to_string(), start.to_string()]];
    let step = std::f64::consts::FRAC_PI_8;
    path.extend((0..=4).map(|i| point(i as f64 * step, false)));
    path.extend((0..=4).rev().map(|i| point(i as f64 * step, true)));
    path.push([format!("{at} {direction} HandleLength"), start.to_string()]);
    let sketch: Vec<_> = path.windows(2).map(|p| json!({"start":p[0],"end":p[1]})).collect();
    json!({"sketch":sketch,"sweep":{"profile":profile,"caps":"end"},"material":"HandleFinish"})
}
