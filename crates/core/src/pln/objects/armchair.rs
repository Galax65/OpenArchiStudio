//! Upright upholstered chair with a raked back. Each cushion has two
//! shells meeting at a flat seam. Only its exposed face is rounded.
use super::{Params, Shape, Value, json};
use std::f64::consts::FRAC_PI_2;

type Point = [String; 2];

fn lines(p: &[Point]) -> Vec<Value> {
    (0..p.len()).map(|i| json!({"start":p[i],"end":p[(i+1)%p.len()]})).collect()
}

/// Sketch a rectangle with independent lower and upper corner radii.
fn pad([left, right]: [&str; 2], [base, top]: [&str; 2], [low, high]: [&str; 2], steps: [usize; 2]) -> Vec<Point> {
    let mut points = Vec::new();
    for (quarter, x, y, r, sx, sy) in
        [(0, right, top, high, -1., -1.), (1, left, top, high, 1., -1.), (2, left, base, low, 1., 1.), (3, right, base, low, -1., 1.)]
    {
        let n = steps[usize::from(quarter < 2)];
        for i in 0..=n {
            let (s, c) = ((quarter as f64 + i as f64 / n as f64) * FRAC_PI_2).sin_cos();
            let shift = |at: &str, d: f64| if d.abs() < 1e-10 { at.to_owned() } else { format!("({at}) + {r} * ({d:.12})") };
            points.push([shift(x, sx + c), shift(y, sy + s)]);
        }
    }
    points
}

fn half(s: &mut Shape, plane: &str, path: [[&str; 2]; 2], profile: &[Point], radius: &str, finish: &str) {
    let mut form = json!({"plane":plane,"sketch":[{"start":path[0],"end":path[1]}],
        "sweep":{"profile":lines(profile)},"end_radius":radius});
    if !finish.is_empty() {
        form["material"] = json!(finish);
    }
    s.forms.push(form);
}

fn leg(s: &mut Shape, left: bool, front: bool, finish: &str) {
    // All four feet taper towards their outside corners.
    let profile = |scale: &str| {
        let x = if left { "-Width / 2" } else { "Width / 2" };
        let y = if front { "ApronFront" } else { "ApronRear" };
        let u = format!("{x} {} LegWidth {scale}", if left { "+" } else { "-" });
        let v = format!("{y} {} LegDepth {scale}", if front { "+" } else { "-" });
        lines(&[[x.into(), y.into()], [u.clone(), y.into()], [u, v.clone()], [x.into(), v]])
    };
    let mut form = json!({"sketch":profile("/ 2"),"top":profile(""),"from":0,"to":"LegHeight"});
    if !finish.is_empty() {
        form["material"] = json!(finish);
    }
    s.forms.push(form);
}

pub(super) fn build(s: &mut Shape, p: &Params, [width, depth, height]: [f64; 3], [frame, seat, back]: [&str; 3]) -> bool {
    let thick = p.get("cushthk");
    let seat_height = p.get("gs_seat_height");
    let corner = p.get("radcushcorner");
    let crown = p.get("gs_arc");
    let edge = p.get("radcushedge");
    let arm_width = width * 50. / 540.;
    let back_lean = 89.;
    let overhang = 31.7;
    if p.get("idetlevel3d") != 1.
        || p.get("ichairsymboltype") != 4.
        || !(thick > 2. * edge && edge > 0. && corner > edge && crown >= corner)
        || width - 2. * arm_width <= 2. * crown
        || height - seat_height + thick <= crown + corner
        || seat_height <= thick + 30.
        || depth - overhang - back_lean <= 2. * corner.max(50.)
        || arm_width <= 12.
    {
        return false;
    }
    // The width includes two padded arms. Seat depth is measured from
    // the front of the projecting cushion to the base of the sloped back.
    for (name, value) in [
        ("SeatHeight", seat_height),
        ("CushionThickness", thick),
        ("CornerRadius", corner),
        ("EdgeRadius", edge),
        ("BackCornerRadius", crown),
        ("BackLean", back_lean),
        ("FrontOverhang", overhang),
        ("ArmWidth", arm_width),
        ("ArmRise", 150.),
        ("ApronHeight", 30.),
        ("LegWidth", width * 40. / 540.),
        ("LegDepth", 40.),
        ("ArmCorner", 2.),
        ("ArmTopRadius", 50.),
        ("ArmEdge", 6.),
    ] {
        s.dims[name] = json!(value);
    }
    s.formulas.extend([
        ("SeatBase", "length", "SeatHeight - CushionThickness"),
        ("LegHeight", "length", "SeatBase - ApronHeight"),
        ("ApronRear", "length", "Depth / 2 - BackLean"),
        ("ApronFront", "length", "FrontOverhang - Depth / 2"),
        ("SeatHalf", "length", "Width / 2 - ArmWidth"),
        ("BackSlope", "number", "BackLean / (Height - SeatBase)"),
        ("BackCos", "number", "1 / sqrt(1 + BackSlope * BackSlope)"),
        ("BackSin", "number", "BackSlope * BackCos"),
        ("BackLength", "length", "(Height - SeatBase) / BackCos"),
        ("BackSeamY", "length", "ApronRear - CushionThickness * BackCos / 2"),
        ("BackSeamZ", "length", "SeatBase + CushionThickness * BackSin / 2"),
    ]);
    for left in [false, true] {
        for front in [false, true] {
            leg(s, left, front, frame);
        }
    }
    s.block(["-Width / 2", "Width / 2"], ["LegHeight", "SeatBase"], ["ApronFront", "ApronRear"], frame);

    let n = (p.first(&["gs_resol"], 12.) as usize / 2).clamp(3, 12);
    let ends = ["-SeatHalf", "SeatHalf"];
    for up in [false, true] {
        let limits = if up { ["-Depth / 2", "ApronRear - FrontOverhang"] } else { ["FrontOverhang - ApronRear", "Depth / 2"] };
        let face = pad(limits, ends, ["CornerRadius"; 2], [n; 2]);
        let end = if up { "SeatHeight" } else { "SeatBase" };
        half(s, "yz", [["0", "SeatHeight - CushionThickness / 2"], ["0", end]], &face, "EdgeRadius", seat);
    }

    // The back starts against the rear edge of the apron. Its two sides
    // extend along opposite normals to the same inclined centre plane.
    let rear = ["ApronRear", "SeatBase"];
    let front = ["ApronRear - CushionThickness * BackCos", "SeatBase + CushionThickness * BackSin"];
    for (end, sign) in [(rear, "-"), (front, "")] {
        let outline = pad(ends, ["0", "BackLength"], ["CornerRadius", "BackCornerRadius"], [n; 2]);
        let face: Vec<_> = outline.into_iter().map(|[x, y]| [format!("{sign}({y})"), x]).collect();
        half(s, "yz", [["BackSeamY", "BackSeamZ"], end], &face, "EdgeRadius", back);
    }
    for (middle, outer, inner) in
        [("ArmWidth / 2 - Width / 2", "-Width / 2", "-SeatHalf"), ("Width / 2 - ArmWidth / 2", "SeatHalf", "Width / 2")]
    {
        for (end, limits) in [(outer, ["ApronFront", "ApronRear"]), (inner, ["-ApronRear", "-ApronFront"])] {
            let face = pad(limits, ["SeatBase", "SeatHeight + ArmRise"], ["ArmCorner", "ArmTopRadius"], [2, n]);
            half(s, "xy", [[middle, "0"], [end, "0"]], &face, "ArmEdge", frame);
        }
    }
    true
}
