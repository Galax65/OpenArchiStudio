//! Cutting planes and shapes as native voids. Each takes only the solids drawn
//! between it and its CUTEND, through a group of theirs, so its place and size
//! may follow the inputs.
use super::*;
use flow::both;

/// A formula shorter than this can stand in another and still be read.
const LONGEST: usize = 900;

/// A void still to be listed after the forms it takes, those from `start` on.
/// Its own `visible` is the test it was opened under.
#[derive(Clone, PartialEq)]
struct Tool {
    start: usize,
    void: Value,
}

#[derive(Clone, PartialEq)]
pub(in super::super) struct Cut {
    id: usize,
    tools: Vec<Tool>,
}

impl Cut {
    pub(super) fn new(b: &mut Builder, voids: Vec<Value>) -> Result<Self> {
        let start = b.data["forms"].as_array().ok_or("missing forms")?.len();
        Ok(Self::of(b, voids.into_iter().map(|void| Tool { start, void }).collect()))
    }

    fn of(b: &mut Builder, tools: Vec<Tool>) -> Self {
        b.opened += 1;
        Self { id: b.opened, tools }
    }

    /// List its voids, each after the solids it takes and only for the inputs
    /// that are here.
    pub(super) fn close(mut self, b: &mut Builder) -> Result<()> {
        // Forms get the group of the innermost cut they are in, so the tool
        // that takes the fewest names them first.
        self.tools.sort_by_key(|tool| std::cmp::Reverse(tool.start));
        let outer = b.guard.clone();
        for Tool { start, mut void } in self.tools {
            b.step()?;
            let mut forms = b.data["forms"].take();
            let own = forms.as_array_mut().and_then(|list| list.get_mut(start..)).unwrap_or_default();
            let groups = grouped(b, own);
            b.data["forms"] = forms;
            if groups.is_empty() {
                continue;
            }
            void["cut_groups"] = json!(groups);
            let opened = void["visible"].as_str().map(str::to_owned);
            b.guard = both(&b.shared, &opened, &outer)?;
            b.push("forms", void)?;
        }
        b.guard = outer;
        Ok(())
    }
}

/// The groups of the solids in `forms`, those with none put in one of their own.
pub(super) fn grouped(b: &mut Builder, forms: &mut [Value]) -> Vec<String> {
    let mut groups = Vec::new();
    let mut fresh = None;
    for form in forms.iter_mut().filter(|form| form.get("void").is_none()) {
        let name = match form["group"].as_str() {
            Some(name) => name.to_owned(),
            None => {
                let name = fresh.get_or_insert_with(|| b.group()).clone();
                form["group"] = json!(name);
                name
            }
        };
        if !groups.contains(&name) {
            groups.push(name);
        }
    }
    groups
}

/// These forms with groups of their own, apart from any other use of the same ones.
pub(super) fn apart(b: &mut Builder, mut forms: Vec<Value>) -> Result<Vec<Value>> {
    let mut names = BTreeMap::new();
    for form in &mut forms {
        b.step()?;
        let mut rename = |name: &mut Value| {
            let known = name.as_str().unwrap_or_default().to_owned();
            *name = json!(names.entry(known).or_insert_with(|| b.group()));
        };
        form.get_mut("group").into_iter().for_each(&mut rename);
        form.get_mut("cut_groups").and_then(Value::as_array_mut).into_iter().flatten().for_each(&mut rename);
    }
    Ok(forms)
}

/// Each solid of `forms` with the voids that cut it.
fn solids(forms: &[Value]) -> Vec<(&Value, Vec<&Value>)> {
    let mut found: Vec<(&Value, Vec<&Value>)> = Vec::new();
    for form in forms {
        if form.get("void").is_none() {
            found.push((form, Vec::new()));
            continue;
        }
        let groups = form["cut_groups"].as_array();
        for (_, voids) in found.iter_mut().filter(|(solid, _)| groups.is_none_or(|groups| groups.contains(&solid["group"]))) {
            voids.push(form);
        }
    }
    found
}

/// The solids of `forms` nothing cuts, and each of the others with its own voids.
fn parted(forms: &[Value]) -> (Vec<Value>, Vec<Vec<Value>>) {
    let (mut whole, mut cut) = (Vec::new(), Vec::new());
    for (solid, voids) in solids(forms) {
        if voids.is_empty() {
            whole.push(solid.clone());
        } else {
            cut.push(std::iter::once(solid).chain(voids).cloned().collect());
        }
    }
    (whole, cut)
}

/// What each tool does to a solid: takes what is inside of it, or leaves only that.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Out,
    In,
}

/// A copy of `base` worked by `tools`. What is to lie inside a body is there only while that body is.
fn worked(b: &mut Builder, base: &[Value], tools: &[(&Value, Side)]) -> Result<Vec<Value>> {
    let mut forms = apart(b, base.to_vec())?;
    let groups = grouped(b, &mut forms);
    if groups.is_empty() {
        return Ok(forms);
    }
    let visible = |form: &Value| form["visible"].as_str().map(str::to_owned);
    let mut test = None;
    for (tool, _) in tools.iter().filter(|(_, side)| *side == Side::In) {
        test = both(&b.shared, &test, &visible(tool))?;
    }
    if test.is_some() {
        for form in &mut forms {
            form["visible"] = json!(both(&b.shared, &visible(form), &test)?);
        }
    }
    for (tool, side) in tools {
        b.step()?;
        let mut form = (*tool).clone();
        if let Some(void) = form.as_object_mut() {
            for key in ["material", "group", "cut_groups"] {
                void.remove(key);
            }
            if *side == Side::In {
                void.remove("visible");
                void.insert("inside".into(), json!(true));
            }
        }
        form["void"] = json!(true);
        form["cuts"] = json!("forms");
        form["cut_groups"] = json!(groups);
        forms.push(form);
    }
    Ok(forms)
}

/// A void of `voids` that itself leaves only what is inside of it can't be told as one body.
fn bodies<'a>(voids: &[&'a Value]) -> Result<Vec<&'a Value>> {
    if voids.iter().any(|void| void.get("inside").is_some()) { Err("group of a cut intersection".into()) } else { Ok(voids.to_vec()) }
}

/// `forms` less the bodies of `others`. Where one of them is cut itself, what its own voids take of it stays.
pub(super) fn difference(b: &mut Builder, forms: Vec<Value>, others: Vec<Value>) -> Result<Vec<Value>> {
    // Those that are cut themselves one after another, after the whole ones.
    let (whole, cut): (Vec<_>, Vec<_>) = parted(&others);
    if cut.len() > 1 {
        let mut made = if whole.is_empty() { forms } else { difference(b, forms, whole)? };
        for other in cut {
            made = difference(b, made, other)?;
        }
        return Ok(made);
    }
    let others: Vec<Value> = whole.into_iter().chain(cut.into_iter().flatten()).collect();
    let others = solids(&others);
    let all: Vec<_> = others.iter().map(|(solid, _)| (*solid, Side::Out)).collect();
    let mut made = worked(b, &forms, &all)?;
    let mut cut = others.iter().enumerate().filter(|(_, (_, voids))| !voids.is_empty());
    let Some((i, (solid, voids))) = cut.next() else { return Ok(made) };
    if cut.next().is_some() {
        return Err("group difference with cut solids".into());
    }
    for void in bodies(voids)? {
        let mut tools = vec![(*solid, Side::In), (void, Side::In)];
        tools.extend(all.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, tool)| *tool));
        made.extend(worked(b, &forms, &tools)?);
    }
    Ok(made)
}

/// What `forms` and the bodies of `others` have in common.
pub(super) fn common(b: &mut Builder, forms: Vec<Value>, others: Vec<Value>) -> Result<Vec<Value>> {
    let mut made = Vec::new();
    for (solid, voids) in solids(&others) {
        let mut tools = vec![(solid, Side::In)];
        tools.extend(bodies(&voids)?.into_iter().map(|void| (void, Side::Out)));
        made.extend(worked(b, &forms, &tools)?);
    }
    Ok(made)
}

/// Drop the groups of voids that take everything before them, and the names no void then reads.
pub(in super::super) fn settle(forms: &mut [Value]) {
    let mut before: Vec<Option<String>> = Vec::new();
    let mut read = BTreeSet::new();
    for form in forms.iter_mut() {
        let own: Vec<String> = form["cut_groups"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect();
        if form.get("void").is_none() {
            let group = form["group"].as_str().map(str::to_owned);
            if !before.contains(&group) {
                before.push(group);
            }
        } else if before.iter().all(|group| group.as_ref().is_some_and(|group| own.contains(group))) {
            if let Some(void) = form.as_object_mut() {
                void.remove("cut_groups");
            }
        } else {
            read.extend(own);
        }
    }
    for form in forms.iter_mut().filter(|form| form["group"].as_str().is_some_and(|group| !read.contains(group))) {
        if let Some(solid) = form.as_object_mut() {
            solid.remove("group");
        }
    }
}

/// What two ways through a script left open, where those opened since `known`
/// are of one way alone. None if it isn't the same cuts for both.
pub(super) fn join(b: &mut Builder, known: usize, yes: Vec<Cut>, no: Vec<Cut>) -> Option<Vec<Cut>> {
    if yes.len() != no.len() {
        return None;
    }
    let pair = |(a, other): (Cut, Cut)| match a.id == other.id {
        true => Some(a),
        false if a.id > known && other.id > known => Some(Cut::of(b, a.tools.into_iter().chain(other.tools).collect())),
        false => None,
    };
    yes.into_iter().zip(no).map(pair).collect()
}

/// A plane as its point, two directions along it and one to the side it takes.
type Plane = ([f64; 3], [[f64; 3]; 3]);

/// The plane CUTPLANE names by where it meets the axes, in metres.
fn crossing(values: &[f64], below: bool) -> Result<Plane> {
    let zeros = values.iter().filter(|v| **v == 0.).count();
    let upright = values.len() == 2 && zeros < 2;
    if values.len() == 3 && zeros > 1 {
        return Err("undefined cutting plane".into());
    }
    // Two axes met at the origin and one not at all give a plane of two axes.
    let through = if values.len() == 2 && zeros == 2 { Some(2) } else { values.iter().position(|v| *v == 0.).filter(|_| !upright) };
    let normal: [f64; 3] = std::array::from_fn(|k| match through {
        Some(axis) => f64::from(u8::from(axis == k)),
        None => values.get(k).filter(|v| **v != 0.).map_or(0., |v| 1. / v),
    });
    let square: f64 = normal.iter().map(|v| v * v).sum();
    if !(1e-18..=1e18).contains(&square) {
        return Err("invalid cutting plane".into());
    }
    let at = normal.map(|v| if through.is_some() { 0. } else { v / square });
    let least = (0..3).min_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs())).unwrap_or(0);
    let u: [f64; 3] = std::array::from_fn(|k| f64::from(u8::from(k == least)) - normal[least] * normal[k] / square);
    let v = frame::cross(normal, u);
    Ok((at, [u, v, normal.map(|v| if below { -v } else { v })]))
}

/// What a cut takes that narrows from its outline to a point, or to an edge along the Y axis, over the axes' own plane. It
/// starts there, or as far `back` from there as is said.
fn tapered(b: &Builder, (ring, turns): &Ring, point: bool, tip: &[String], back: Option<&str>) -> Result<Value> {
    // A body that ends in nothing isn't one: the last of it is left out.
    const NEAREST: f64 = 0.9999;
    let [x, y, z, far] = tip else { return Err("invalid cutting shape".into()) };
    // To a point the depth is told along the way there, and to an edge across the plane.
    let way = match [x, y, z].map(|c| number(c)) {
        _ if !point || section::same(x, "0") && section::same(y, "0") => z.clone(),
        [Ok(x), Ok(y), Ok(z)] => (x.hypot(y).hypot(z) * z.signum()).to_string(),
        _ => b.shared.keep(format!("if(({z})<(0),-1,1)*sqrt(({x})^2+({y})^2+({z})^2)"))?,
    };
    let far = match (number(far), number(&way)) {
        (Ok(0.), _) => way.clone(),
        (Ok(far), Ok(way)) => (far.abs() * way.signum()).to_string(),
        _ => far.clone(),
    };
    let part = match (number(&far), number(&way)) {
        _ if section::same(&far, &way) => NEAREST.to_string(),
        (Ok(far), Ok(z)) if z == 0. || far / z > 1. || far / z <= 0. => return Err("invalid cutting shape".into()),
        (Ok(far), Ok(z)) => (far / z).min(NEAREST).to_string(),
        _ => b.shared.keep(format!("min({NEAREST},abs(({far})/({way})))"))?,
    };
    let start = match back.map(|back| (number(back), number(z), back)) {
        None => "0".to_owned(),
        Some((Ok(back), Ok(z), _)) => (-back / z.abs()).to_string(),
        Some((.., back)) => b.shared.keep(format!("-({back})/abs({z})"))?,
    };
    let [x, y, z] = [x, y, z].map(|c| mm(c));
    let along = |from: &str, to: &str, part: &str| -> Result<String> {
        let way = add(to, &frame::scale(from, -1.));
        let way = number(from).and_then(|a| Ok(number(to)? - a)).map_or(way, |d| d.to_string());
        let step = frame::product(&way, part);
        Ok(match (number(from), number(&step)) {
            (Ok(a), Ok(d)) => (a + d).to_string(),
            _ => b.shared.keep(add(from, &step))?,
        })
    };
    let drawn = |part: &str| -> Result<Value> {
        let ends = ring.iter().map(|[a, c]| Ok([along(a, &x, part)?, if point { along(c, &y, part)? } else { c.clone() }]));
        let ends: Vec<[String; 2]> = ends.collect::<Result<_>>()?;
        let mut lines = section::lines(&ends[..ends.len() - 1], true);
        for (i, turn) in turns {
            lines.get_mut(*i).ok_or("missing arc start")?["turn"] = turn.clone();
        }
        Ok(json!(lines))
    };
    let (low, high) = (drawn(&start)?, drawn(&part)?);
    let (foot, end) = (along("0", &z, &start)?, along("0", &z, &part)?);
    let mut form = if number(&z).is_ok_and(|z| z < 0.) {
        json!({"sketch":high,"top":low,"from":end,"to":foot})
    } else {
        json!({"sketch":low,"top":high,"from":foot,"to":end})
    };
    if !turns.is_empty() {
        form["circle_segments"] = frame::sides(b);
    }
    Ok(form)
}

impl Context<'_> {
    /// The void of one cutting statement, in these coordinates and for the
    /// inputs that are here.
    pub(super) fn cutter(&mut self, b: &mut Builder, scope: &mut flow::Scope<'_>, op: &str, rest: &str) -> Result<Option<Value>> {
        let frame = scope.offsets.last().cloned().ok_or("coordinate stack")?;
        let values = operands(b, rest, &mut scope.buffer)?;
        if scope.role == "2DSC" { Ok(None) } else { self.cutting(b, frame, op, &values) }
    }

    /// A hole of its own that a door or a window cuts through its wall, or a niche into it.
    pub(super) fn wall_cut(&mut self, b: &mut Builder, scope: &mut flow::Scope<'_>, niche: bool, rest: &str) -> Result<()> {
        let frame = scope.offsets.last().cloned().ok_or("coordinate stack")?;
        let mut values = operands(b, rest, &mut scope.buffer)?;
        if scope.role == "2DSC" {
            return Ok(());
        }
        if !niche && values.len() > 2 {
            // It says nothing of how far it goes.
            values.insert(2, "0".into());
        }
        let Some(mut void) = self.cutting(b, frame, if niche { "cutform" } else { "cutpolya" }, &values)? else { return Ok(()) };
        // One without an end goes through the wall, however thick that is.
        if void["reach"].take() != Value::Null {
            let [from, to] = crate::convert::host::through();
            let square = void["plane"] == "xz" && void["transforms"].is_null();
            let given = ["from", "to"].map(|key| void[key].as_str().map(str::to_owned));
            for (k, key, wall, far, past, step) in [(0, "from", from, "-10000", "min", "-"), (1, "to", to, "10000", "max", "+")] {
                if given[k].is_some() {
                    continue;
                }
                void[key] = match &given[1 - k] {
                    // One that starts beyond the wall still has a length, and cuts nothing.
                    Some(end) if square && end.len() < LONGEST => json!(format!("{past}({wall}, ({end}) {step} 1)")),
                    _ => json!(if square { wall } else { far }),
                };
            }
        }
        void["cuts"] = json!("host");
        if let Some(fields) = void.as_object_mut() {
            fields.retain(|_, value| !value.is_null());
        }
        b.push("forms", void)
    }

    fn cutting(&mut self, b: &mut Builder, mut frame: Frame, op: &str, values: &[String]) -> Result<Option<Value>> {
        let void = match op {
            "cutplane" | "cutplane{2}" | "cutplane{3}" => {
                let (fields, side) = match values {
                    [_, _] if op == "cutplane{2}" => (&values[..1], None),
                    [x @ .., side] if x.len() == 3 => (x, Some(side)),
                    // The first form of the statement forgets the side once it is given a status.
                    [x @ .., side, _] if x.len() == 3 => (x, (op == "cutplane{3}").then_some(side)),
                    fields if fields.len() < 4 => (fields, None),
                    _ => return Err("invalid cutting plane".into()),
                };
                if fields.len() < 2 {
                    if let [angle] = fields {
                        frame.model_transform("rotx", std::slice::from_ref(angle))?;
                    }
                    frame = frame.on_plane([0.; 3], frame::LEVEL)?;
                } else {
                    let fixed = |v: &String| b.fixed::<f64>(v, "dynamic cutting plane");
                    let below = side.map(fixed).transpose()?.is_some_and(|side| side != 0.);
                    let (at, axes) = crossing(&fields.iter().map(fixed).collect::<Result<Vec<_>>>()?, below)?;
                    frame = frame.on_plane(at, axes)?;
                }
                frame.void(json!({}), [Some("0".into()), None])?
            }
            "cutpoly" | "cutpolya" | "cutform" | "cutform{2}" => {
                let start = match op {
                    "cutpoly" => 1,
                    "cutpolya" => 3,
                    _ => 7,
                };
                let n = b.fixed::<usize>(values.first().ok_or("missing vertex count")?, "dynamic vertex count")?;
                if !(2..=128).contains(&n) || values.len() < start {
                    return Err("invalid cutting shape".into());
                }
                let whole = |v: &String, why: &str| b.fixed::<i32>(v, why);
                let status = if start == 7 { whole(&values[2], "dynamic cutting shape")? } else { 24 };
                let method = if start == 7 { whole(&values[1], "dynamic cutting shape")? } else { 1 };
                if !(1..=3).contains(&method) {
                    return Err("invalid cutting shape".into());
                }
                let stride = match op {
                    "cutpoly" => 2,
                    _ if status & 256 != 0 => 4,
                    _ => 3,
                };
                let (rows, after) = values[start..].split_at_checked(n * stride).ok_or("invalid cutting shape")?;
                let way = match (op, after) {
                    (_, []) if method != 1 => None,
                    (_, []) if start == 7 => Some(&values[3..6]),
                    (_, _) if start == 7 => return Err("invalid cutting shape".into()),
                    (_, []) => None,
                    (_, way @ [_, _, _]) => Some(way),
                    _ => return Err("invalid cutting shape".into()),
                };
                if let Some(way) = way {
                    let way = way.iter().map(|v| b.fixed::<f64>(v, "dynamic cutting direction")).collect::<Result<Vec<_>>>()?;
                    frame.lean([way[0], way[1], way[2]])?;
                }
                // How far it goes along its direction: a polygon's cut has no
                // end, and may start at some distance.
                let start_at = match values.get(2).filter(|_| op == "cutpolya").map(|at| (at, number(at))) {
                    None | Some((_, Ok(0.))) => None,
                    Some((at, Ok(_))) => Some(mm(at)),
                    // Nought is no start at all: from so far back that nothing reaches it.
                    Some((at, Err(_))) => Some(b.shared.keep(format!("if(({at})=(0),-100000,({at})*1000)"))?),
                };
                let mut rows: Vec<String> = rows.chunks_exact(stride).flat_map(|row| &row[..stride.min(3)]).cloned().collect();
                // Bit 5 says which edges of the cut show their line.
                for status in rows.iter_mut().skip(2).step_by(3).filter(|_| start == 7) {
                    if let Ok(flag) = status.parse::<i32>()
                        && flag >= 0
                        && (flag % 100) & 16 != 0
                    {
                        *status = (flag - 16).to_string();
                    }
                }
                if method != 1 {
                    let mut outline = self.outline(b, &mut Frame::default(), &rows, stride.min(3), false)?.filled()?;
                    // A circle is two halves of itself.
                    if let Some(([x, y], r)) = outline.circles.pop() {
                        let side = |sign: f64| -> Result<[String; 2]> { Ok([b.shared.keep(add(&x, &frame::scale(&r, sign)))?, y.clone()]) };
                        let ends: [[String; 2]; 2] = [side(1.)?, side(-1.)?];
                        let turns = BTreeMap::from([(0, json!(180)), (1, json!(180))]);
                        outline.rings.push((vec![ends[0].clone(), ends[1].clone(), ends[0].clone()], turns));
                    }
                    // Arcs stay arcs on the way to a point, and not on the way to an edge.
                    let ring = outline.rings.pop().filter(|(_, turns)| method == 2 || turns.is_empty());
                    let Some(ring) = ring.filter(|_| outline.is_empty()) else {
                        return Err("tapered cutting shape".into());
                    };
                    // The other way from its end it has none: far enough to come out of any wall.
                    let back =
                        (status & 16 != 0).then(|| b.vars.get("wall_thickness").map_or_else(|| "10".to_owned(), |wall| add("1", wall)));
                    // Without an end it goes as far as it narrows.
                    let mut tip = values[3..7].to_vec();
                    if status & 8 != 0 {
                        tip[3] = "0".into();
                    }
                    let mut form = tapered(b, &ring, method == 2, &tip, back.as_deref())?;
                    frame.hold(&mut form)?;
                    if status & 32 != 0 {
                        form["inside"] = json!(true);
                    }
                    return Ok(Some(self.taking(b, form)));
                }
                let form = self.outline(b, &mut frame, &rows, stride.min(3), false)?.filled()?.sketch(&frame, frame::sides(b))?;
                let depth = values.get(6).map(|d| mm(d));
                let mut void = match (status & 24, depth) {
                    (0, Some(depth)) => {
                        if number(&depth) == Ok(0.) {
                            return Ok(None);
                        }
                        frame.sweep(form, &depth)?
                    }
                    (16, depth @ Some(_)) => frame.void(form, [None, depth])?,
                    (24, _) => frame.void(form, [start_at, None])?,
                    _ => return Err("unsupported cutting extent".into()),
                };
                if status & 32 != 0 {
                    void["inside"] = json!(true);
                }
                void
            }
            _ => return Err(format!("unsupported {}", short(op))),
        };
        Ok(Some(self.taking(b, void)))
    }

    /// A body as a void that takes the solids of its cut, for the inputs that are here.
    fn taking(&mut self, b: &Builder, mut void: Value) -> Value {
        void["void"] = json!(true);
        void["cuts"] = json!("forms");
        if let Some(test) = &b.guard {
            void["visible"] = json!(test);
        }
        self.warn("cut face attributes require mapping");
        void
    }

    /// A cylinder or a cone whose ends lean on its axis by `angles`: one that
    /// reaches past both, less what lies beyond their planes.
    pub(super) fn leaning(&mut self, b: &mut Builder, frame: &Frame, height: &str, radii: [&str; 2], angles: [&str; 2]) -> Result<()> {
        // How much wider it gets with each step up, and at each end how far past it the leaning plane meets the side.
        let slope = match (radii.map(number), number(height)) {
            _ if radii[0] == radii[1] => "0".to_owned(),
            ([Ok(low), Ok(high)], Ok(height)) if height != 0. => ((high - low) / height).to_string(),
            _ => b.shared.keep(format!("(({})-({}))/({height})", radii[1], radii[0]))?,
        };
        let mut over = Vec::new();
        for (angle, (radius, sign)) in angles.into_iter().zip(radii.into_iter().zip([1., -1.])) {
            let lean = match number(angle) {
                Ok(a) if a > 0. && a < 180. => (90. - a).to_radians().tan().abs().to_string(),
                Ok(_) => return Err("invalid cone end".into()),
                Err(_) => format!("abs(tan(90-({angle})))"),
            };
            let straight = frame::product(radius, &lean);
            over.push(match (number(&slope), number(&lean)) {
                (Ok(0.), _) => straight,
                (Ok(slope), Ok(lean)) if 1. + sign * slope * lean <= 1e-6 => return Err("cone cut along its side".into()),
                (Ok(slope), Ok(lean)) => frame::scale(&straight, 1. / (1. + sign * slope * lean)),
                _ => b.shared.keep(format!("({straight})/max(0.001,1+({sign})*({slope})*({lean}))"))?,
            });
        }
        let wide = |radius: &str, by: &str, sign: f64| match (number(radius), number(&slope), number(by)) {
            (_, Ok(0.), _) => radius.to_owned(),
            (Ok(radius), Ok(slope), Ok(by)) => (radius + sign * slope * by).max(0.).to_string(),
            _ => format!("max(0,({radius})+({sign})*({slope})*({by}))"),
        };
        let ends = [wide(radii[0], &over[0], -1.), wide(radii[1], &over[1], 1.)];
        let start = b.data["forms"].as_array().ok_or("missing forms")?.len();
        let mut below = frame.clone();
        below.at = frame.point("0", "0", &frame::scale(&over[0], -1.));
        let whole = limited(add(&add(&over[0], height), &over[1]))?;
        if radii[0] == radii[1] {
            below.cylinder(b, &whole, radii[0])?;
        } else {
            below.cone(b, &whole, [&ends[0], &ends[1]])?;
        }
        let mut voids = Vec::new();
        for (at, angle, side) in [("0", angles[0], -1.), (height, angles[1], 1.)] {
            let lean = number(angle).map_or_else(|_| add(angle, "-90"), |a| (a - 90.).to_string());
            if lean == "0" {
                continue;
            }
            let mut end = frame.clone();
            end.at = frame.point("0", "0", at);
            end.model_transform("roty", &[lean])?;
            let end = end.on_plane([0.; 3], [[1., 0., 0.], [0., 1., 0.], [0., 0., side]])?;
            let mut void = end.void(json!({}), [Some("0".into()), None])?;
            void["void"] = json!(true);
            void["cuts"] = json!("forms");
            voids.push(Tool { start, void });
        }
        Cut::of(b, voids).close(b)
    }
}
