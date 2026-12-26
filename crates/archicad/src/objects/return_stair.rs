//! Two flights with a common return landing. Keep each finish, the
//! inclined structural profiles and the members of each guard separate.
use super::*;

pub(super) fn build(object: &mut Object<'_>, steps: usize) -> bool {
    let p = object.p;
    let well = object.d - 2. * p.get("flightwidth");
    let tread = p.get("treadthickness");
    let cover = p.get("risercoverthk");
    let slab = p.get("stairslabthk");
    let going = p.get("treaddepth");
    let run = steps as f64 * going;
    let rise = object.h / (2 * steps) as f64;
    let nose = p.get("nosing");
    let post = p.get("rightrailpostsize");
    let bar = p.get("rightrailbarthk");
    let depth = p.get("rightrailbardepth");
    let height = p.get("rightrailheight");
    let distance = p.get("rightraildist");
    let bars = p.get("nbarsrightrail");
    if p.get("stairbasetype_m") != 1.
        || p.get("brisercover") != 1.
        || (object.w - run - p.get("flightwidth")).abs() > 0.1
        || !(0.1..rise).contains(&tread)
        || !(0.1..going / 2.).contains(&cover)
        || !(0.0..going).contains(&nose)
        || slab >= object.h / 2. - tread
        || p.get("brightrail") != 1.
        || p.get("bleftrail") != 1.
        || p.get("bsamerails") != 1.
        || p.get("rightrailtype_m") != 10.
        || p.get("rightrailframethk") != post
        || p.get("rightrailoffset") != 0.
        || !(1.0..going).contains(&post)
        || !(1.0..=post).contains(&depth)
        || !(1.0..=post).contains(&bar)
        || bars.fract() != 0.
        || !(1.0..=MAX_GUARD_BARS as f64).contains(&bars)
        || height <= post + 3. * bar
        || well < post * 2.
        || steps < 5
        || (object.d - post) < 4.5 * going
        || p.get("flightwidth") < going + post
    {
        return false;
    }

    let structure = object.finish("StructureFinish", &["matbase"]);
    let riser = object.finish("RiserFinish", &["matriser", "matbase"]);
    let finish = object.finish("TreadFinish", &["mattread", "matbase"]);
    let handrail = object.finish("RailFinish", &["mathandrail", "matpost"]);
    let upright = object.finish("PostFinish", &["matpost", "mathandrail"]);
    let grille = object.finish("BarFinish", &["matbar", "matpost"]);
    let s = &mut object.shape;
    for (name, value) in [
        ("WellWidth", well),
        ("SlabThickness", slab),
        ("TreadThickness", tread),
        ("RiserCover", cover),
        ("Nosing", nose),
        ("RailHeight", height),
        ("RailClearance", distance),
        ("PostWidth", post),
        ("BarWidth", bar),
        ("BarDepth", depth),
        ("PanelBand", p.first(&["sbh"], 150.)),
    ] {
        s.dims[name] = json!(value);
    }
    s.dims["GuardBars"] = json!(bars as usize);
    s.derive([
        ("Flight", "length", "(Depth - WellWidth) / 2"),
        ("FlightRun", "length", "Width - Flight"),
        ("Going", "length", &format!("FlightRun / {steps}")),
        ("Rise", "length", &format!("Height / {}", 2 * steps)),
        ("Slope", "number", "Rise / Going"),
        ("VerticalSlab", "length", "SlabThickness * sqrt(1 + Slope * Slope)"),
        ("Knee", "length", "(VerticalSlab - SlabThickness) / Slope"),
        ("HalfLevel", "length", "Height / 2 - TreadThickness"),
        ("Soffit", "length", "HalfLevel - SlabThickness"),
        ("GuardLift", "length", "RailHeight + RailClearance + Rise / 2 - PostWidth"),
        ("LandingRail", "length", "Height / 2 + GuardLift"),
        ("ReturnSlope", "number", "(Going / 2 - PostWidth) * Slope / (WellWidth + PostWidth)"),
    ]);
    flights(s, steps, structure, riser, finish);
    let bays = |n: f64| n.round().clamp(2., 64.) as usize - 1;
    let across = bays((object.d - post) / (3. * going) + 1.);
    let lower = bays((2 * steps - 1) as f64 / 4.);
    let upper = bays((steps - 1) as f64 / 2. + 1.);
    let guard = Guard { rail: handrail, post: upright, infill: grille };
    let mut add = |side: Side, at: &str, profile: Run| guard.draw(s, side, at, profile);
    for side in ["0", "Flight - PostWidth"] {
        add(
            Side::X,
            side,
            Run {
                tag: "Lower",
                bays: lower,
                lo: "Going / 2",
                hi: "FlightRun - Going / 2",
                slope: "Slope",
                height: "GuardLift + Rise",
                left: End::Extend("0"),
                right: End::Split,
            },
        );
    }
    let middle = "FlightRun - Going / 2";
    let far = "Width - PostWidth / 2";
    let upper_end = "FlightRun + Going / 2";
    let floor = |tag, bays, lo, hi, right| Run { tag, bays, lo, hi, height: "LandingRail", slope: "0", left: End::Split, right };
    add(Side::X, "0", floor("OuterLower", bays((object.w - run + going / 2. - post / 2.) / (3. * going) + 1.), middle, far, End::Full));
    add(Side::Y, "Width - PostWidth", floor("OuterBack", across, "PostWidth", "Depth - PostWidth", End::Split));
    add(
        Side::X,
        "Depth - PostWidth",
        floor("OuterUpper", bays((object.w - run + going / 2.) / (3. * going) + 1.), upper_end, far, End::Full),
    );
    add(
        Side::X,
        "Flight - PostWidth",
        floor("WellLower", bays((object.w - run + going / 2.) / (3. * going) + 1.), middle, "FlightRun + PostWidth / 2", End::Full),
    );
    add(
        Side::Y,
        "FlightRun",
        Run {
            tag: "WellBack",
            bays: across - 1,
            lo: "Flight - PostWidth",
            hi: "Depth - Flight - PostWidth / 2",
            slope: "ReturnSlope",
            height: "LandingRail - ReturnSlope * PostWidth",
            left: End::Trim,
            right: End::Full,
        },
    );
    let returning = |tag, hi, right| Run {
        tag,
        bays: upper,
        lo: "Going / 2",
        hi,
        slope: "-Slope",
        height: "Height + GuardLift",
        left: End::Extend("0"),
        right,
    };
    add(Side::X, "Depth - Flight", returning("WellUpper", middle, End::Extend("FlightRun + PostWidth")));
    add(Side::X, "Depth - PostWidth", returning("Upper", upper_end, End::Split));
    true
}

fn flights(s: &mut Shape, n: usize, base: &str, riser: &str, tread: &str) {
    let x = |d: &str| format!("({d}) - Width / 2");
    let y = |d: &str| format!("({d}) - Depth / 2");
    let first = ["0", "Flight"];
    let second = ["Depth - Flight", "Depth"];
    let flight = |s: &mut Shape, ys: [&str; 2], points: Vec<Value>| {
        s.forms.push(json!({"plane":"xz","profile":points,"from":y(ys[0]),"to":y(ys[1]),"material":base}));
    };
    let mut lower = vec![json!([x("RiserCover"), 0])];
    let mut upper =
        vec![json!([x("FlightRun"), "Soffit"]), json!([x("FlightRun"), "HalfLevel"]), json!([x("FlightRun - RiserCover"), "HalfLevel"])];
    for j in 0..n {
        let bottom = format!("{} * Rise - TreadThickness", j + 1);
        let top = format!("HalfLevel + {} * Rise", j + 1);
        let near = format!("{j} * Going + RiserCover");
        let far = format!("{} * Going + RiserCover", j + 1);
        lower.push(json!([x(&near), bottom]));
        if j + 1 < n {
            lower.push(json!([x(&far), bottom]));
        }
        upper.push(json!([x(&format!("FlightRun - ({near})")), top]));
        let edge = if j + 1 == n { "0".to_owned() } else { format!("FlightRun - ({far})") };
        upper.push(json!([x(&edge), top]));
    }
    lower.extend([
        json!([x("Width"), "HalfLevel"]),
        json!([x("Width"), "Soffit"]),
        json!([x("FlightRun + Knee"), "Soffit"]),
        json!([x("VerticalSlab / Slope"), 0]),
    ]);
    upper.extend([json!([x("0"), "Height - TreadThickness - VerticalSlab"]), json!([x("FlightRun - Knee"), "Soffit"])]);
    flight(s, first, lower);
    flight(s, second, upper);
    let mut slab = |[a, b]: [&str; 2], [c, d]: [&str; 2], z: [&str; 2], material: &str, count: usize, step: &str| {
        s.block([&x(a), &x(b)], z, [&y(c), &y(d)], material);
        if count > 1
            && let Some(form) = s.forms.last_mut()
        {
            form["repeat"] = json!([[count, step, 0, "Rise"]]);
        }
    };
    for ys in [["Flight", "Depth - Flight"], second] {
        slab(["FlightRun", "Width"], ys, ["Soffit", "HalfLevel"], base, 1, "0");
    }
    slab(["0", "RiserCover"], first, ["0", "Rise - TreadThickness"], riser, n, "Going");
    slab(["FlightRun - RiserCover", "FlightRun"], second, ["Height / 2", "HalfLevel + Rise"], riser, n, "-Going");
    slab(["-Nosing", "Going + RiserCover"], first, ["Rise - TreadThickness", "Rise"], tread, n - 1, "Going");
    slab(["FlightRun - Going - Nosing", "FlightRun"], first, ["HalfLevel", "Height / 2"], tread, 1, "0");
    slab(["FlightRun", "Width"], ["0", "Depth - Flight"], ["HalfLevel", "Height / 2"], tread, 1, "0");
    slab(["FlightRun - RiserCover", "Width"], second, ["HalfLevel", "Height / 2"], tread, 1, "0");
    slab(
        ["FlightRun - Going - RiserCover", "FlightRun + Nosing"],
        second,
        ["HalfLevel + Rise", "Height / 2 + Rise"],
        tread,
        n - 1,
        "-Going",
    );
    slab(["0", "Going + Nosing"], second, ["Height - TreadThickness", "Height"], tread, 1, "0");
}

#[derive(Copy, Clone)]
enum Side {
    X,
    Y,
}
#[derive(Copy, Clone)]
enum End {
    /// Continue the cap beyond a complete post to this coordinate.
    Extend(&'static str),
    /// Mitre between runs. Each run carries half the shared post.
    Split,
    Full,
    /// The perpendicular guard occupies the first post and part of the bay.
    Trim,
}
struct Run {
    tag: &'static str,
    bays: usize,
    lo: &'static str,
    hi: &'static str,
    slope: &'static str,
    height: &'static str,
    left: End,
    right: End,
}

struct Guard {
    rail: &'static str,
    post: &'static str,
    infill: &'static str,
}

impl Guard {
    fn draw(&self, s: &mut Shape, side: Side, at: &str, r: Run) {
        let Run { tag, bays, lo, hi, slope, height, left, right } = r;
        let (plane, along, across) = match side {
            Side::X => ("xz", "Width", "Depth"),
            Side::Y => ("yz", "Depth", "Width"),
        };
        let step = format!("{tag}Spacing");
        let gap = format!("{tag}Gap");
        if !s.formulas.iter().any(|(key, _, _)| key == &step) {
            s.derive([
                (&step, "length", &format!("(({hi}) - ({lo})) / {bays}")),
                (&gap, "length", &format!("({step} - PostWidth - GuardBars * BarWidth) / (GuardBars + 1)")),
            ]);
        }
        let length = format!("({hi}) - ({lo})");
        let pitch = format!("({gap} + BarWidth)");
        let tangent = |t: &str| format!("({height}) + ({t}) * ({slope})");
        let coordinate = |t: &str| format!("({lo}) + ({t}) - {along} / 2");
        // Construct members in the run's vertical plane. Distances are
        // measured along the horizontal projection from the first post.
        let mut member = |a: &str,
                          b: &str,
                          foot: Option<&str>,
                          bottom: &str,
                          top: &str,
                          material: &str,
                          fill: bool,
                          rows: usize,
                          cols: Option<&str>,
                          visible: Option<&str>| {
            let u = coordinate(a);
            let v = coordinate(b);
            let lower = |t: &str| format!("{} + ({bottom})", tangent(foot.unwrap_or(t)));
            let upper = |t: &str| format!("{} + ({top})", tangent(t));
            let (start, depth) = if fill { ("(PostWidth - BarDepth) / 2", "BarDepth") } else { ("0", "PostWidth") };
            let from = format!("({at}) + {start} - {across} / 2");
            let to = format!("{from} + {depth}");
            let mut form = json!({"plane":plane,"profile":[[u,lower(a)],[v,lower(b)],[v,upper(b)],[u,upper(a)]],
                "from":from,"to":to});
            if !material.is_empty() {
                form["material"] = json!(material);
            }
            let mut repeat = Vec::new();
            for (count, d) in [((rows > 1).then(|| json!(rows)), &step), (cols.map(|x| json!(x)), &pitch)] {
                if let Some(count) = count {
                    let dz = format!("{d} * ({slope})");
                    repeat.push(match side {
                        Side::X => json!([count, d, 0, dz]),
                        Side::Y => json!([count, 0, d, dz]),
                    });
                }
            }
            if !repeat.is_empty() {
                form["repeat"] = json!(repeat);
            }
            if let Some(v) = visible {
                form["visible"] = json!(v);
            }
            s.forms.push(form);
        };
        let end = |kind: End, position: &str, sign: &str| match kind {
            End::Extend(x) => format!("({x}) - ({lo})"),
            End::Split => position.to_owned(),
            End::Full => format!("{position} {sign} PostWidth / 2"),
            End::Trim => "PostWidth".to_string(),
        };
        member(&end(left, "0", "-"), &end(right, &length, "+"), None, "0", "PostWidth", self.rail, false, 1, None, None);
        // Horizontal post feet and sloping heads under the handrail.
        let mut post = |center: &str, a: bool, b: bool, count: usize| {
            let low = if a { center.to_string() } else { format!("{center} - PostWidth / 2") };
            let high = if b { center.to_string() } else { format!("{center} + PostWidth / 2") };
            member(&low, &high, Some(center), "-GuardLift", "0", self.post, false, count, None, None);
        };
        if !matches!(left, End::Trim) {
            post("0", matches!(left, End::Split), false, 1);
        }
        if bays > 1 {
            post(&step, false, false, bays - 1);
        }
        post(&length, false, matches!(right, End::Split), 1);

        // Only the first bay at the inside corner is clipped. Subsequent
        // bays share a recipe, including each row of decorative spacers.
        let trim = matches!(left, End::Trim);
        for (start, count, cut) in if trim { [(0, 1, true), (1, bays - 1, false)] } else { [(0, bays, false), (0, 0, false)] } {
            if count == 0 {
                continue;
            }
            let u = format!("{start} * {step} + PostWidth / 2");
            let v = format!("{} * {step} - PostWidth / 2", start + 1);
            let mut bar = |a: &str, b: &str, z: &str, w: &str, cols, visible: Option<&str>| {
                let clipped = if cut { format!("max(PostWidth, {a})") } else { a.to_owned() };
                let show = if cut {
                    let span = format!("({b}) > ({clipped})");
                    Some(visible.map(|v| format!("and({v},{span})")).unwrap_or(span))
                } else {
                    visible.map(str::to_owned)
                };
                member(&clipped, b, None, z, w, self.infill, true, count, cols, show.as_deref());
            };
            let foot = "PostWidth - RailHeight";
            let seat = "PostWidth - RailHeight + BarWidth";
            bar(&u, &v, foot, seat, None, None);
            // At the turn each end can land on either side of the
            // intersecting guard as the number of bars changes.
            let bands = if cut { MAX_GUARD_BARS + 1 } else { 1 };
            for i in 0..bands {
                let upright = (!cut).then_some("GuardBars");
                let spaces = (!cut).then_some("GuardBars + 1");
                let a = format!("{u} + {i} * {pitch}");
                let b = format!("{a} + {gap}");
                let start = format!("{a} + ({gap} - BarWidth) / 2");
                let end = format!("{start} + BarWidth");
                let ledge = format!("{seat} + PanelBand");
                let show = format!("GuardBars >= {i}");
                let mask = cut.then_some(show.as_str());
                if i < MAX_GUARD_BARS {
                    let picket = format!("GuardBars > {i}");
                    bar(&b, &format!("{b} + BarWidth"), seat, "0", upright, cut.then_some(&picket));
                }
                bar(&start, &end, seat, &ledge, spaces, mask);
                bar(&start, &end, "-PanelBand", "0", spaces, mask);
                let visible = if cut { format!("and({show}, {gap} > 0)") } else { format!("{gap} > 0") };
                bar(&a, &b, &ledge, &format!("{ledge} + BarWidth"), spaces, Some(&visible));
                bar(&a, &b, "-PanelBand - BarWidth", "-PanelBand", spaces, Some(&visible));
            }
        }
    }
}
