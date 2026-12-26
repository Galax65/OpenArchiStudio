//! Scripts of our own, and what the translator draws for them.
use super::*;

type P3 = [f64; 3];

struct Drawn {
    forms: Vec<Value>,
    symbols: Vec<Value>,
    needs: Vec<String>,
    issues: Vec<String>,
}

/// Runs one script of a part placed on its own, with the inputs `Width` as `a` and `Flag` as `flag`.
fn run_in(signature: &str, role: &str, script: &str) -> Result<Drawn> {
    let part = Part { signature: signature.into(), ..Part::default() };
    let entry = Entry { path: "Part.gsm".into(), part: Some(part), ..Entry::default() };
    let (catalog, mut issues) = (Catalog::default(), Vec::new());
    let mut b = Builder::new();
    b.shared.on = true;
    b.input("Width", "length", json!(1000)).unwrap();
    b.input("Flag", "yesno", json!(true)).unwrap();
    b.vars.insert("a".into(), "(Width / 1000)".into());
    b.vars.insert("flag".into(), "Flag".into());
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert(role.into(), script.into());
    let attempt = translate(&catalog, &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false)?;
    if attempt.stopped.contains(&true) {
        return Err(issues.iter().find(|i| i.contains("DSC:")).cloned().unwrap_or_default());
    }
    let mut take = |key: &str| b.data[key].as_array_mut().map(std::mem::take).unwrap_or_default();
    Ok(Drawn { forms: take("forms"), symbols: take("symbols"), needs: b.structural(), issues })
}

fn model(script: &str) -> Vec<Value> {
    run_in("GSYM", "3DSC", script).unwrap_or_else(|why| panic!("{why}: {script}")).forms
}

fn plan(script: &str) -> Vec<Value> {
    run_in("GSYM", "2DSC", script).unwrap_or_else(|why| panic!("{why}: {script}")).symbols
}

fn stop(script: &str) -> String {
    run_in("GSYM", "3DSC", script).err().unwrap_or_default()
}

/// How wide the block is that a formula sizes, in millimetres.
fn size(setup: &str, formula: &str) -> f64 {
    let forms = model(&format!("{setup}\nblock {formula}, 1, 1"));
    let xs = forms[0]["profile"].as_array().unwrap().iter().map(|p| p[0].as_str().unwrap().parse::<f64>().unwrap());
    xs.fold(0., f64::max)
}

/// The faces of a body as fans, by the point each starts from. They cover a hollow face more than once, and cancel out.
fn faces_of(form: &Value) -> Vec<Vec<[P3; 3]>> {
    let points: Vec<P3> = serde_json::from_value(form["polyhedron"]["points"].clone()).unwrap();
    let faces: Vec<Vec<Vec<usize>>> = serde_json::from_value(form["polyhedron"]["faces"].clone()).unwrap();
    let fan = |ring: &Vec<usize>| (1..ring.len() - 1).map(|i| [ring[0], ring[i], ring[i + 1]].map(|i| points[i])).collect::<Vec<_>>();
    faces.iter().map(|face| face.iter().flat_map(fan).collect()).collect()
}

/// What a closed body holds, in cubic metres.
fn volume(form: &Value) -> f64 {
    assert!(form.get("allow_surface").is_none(), "an open surface");
    let dot = |a: P3, b: P3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: P3, b: P3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    faces_of(form).iter().flatten().map(|[p, q, r]| dot(*p, cross(*q, *r))).sum::<f64>().abs() / 6e9
}

fn area(form: &Value) -> f64 {
    let part = |[p, q, r]: &[P3; 3]| -> P3 {
        let (u, v): (P3, P3) = (std::array::from_fn(|i| q[i] - p[i]), std::array::from_fn(|i| r[i] - p[i]));
        std::array::from_fn(|i| u[(i + 1) % 3] * v[(i + 2) % 3] - u[(i + 2) % 3] * v[(i + 1) % 3])
    };
    let whole = |face: Vec<[P3; 3]>| (0..3).map(|i| face.iter().map(|t| part(t)[i]).sum::<f64>().powi(2)).sum::<f64>().sqrt() / 2e6;
    faces_of(form).into_iter().map(whole).sum()
}

fn near(found: f64, expected: f64, share: f64) {
    assert!((found - expected).abs() <= expected.abs() * share + 1e-9, "{found} is not {expected}");
}

#[test]
fn every_kind_of_loop_draws_as_often_as_it_says() {
    for (script, count) in [
        ("i = 0\nwhile i < 3 do\nblock 1, 1, 1\ni = i + 1\nendwhile", 3),
        ("i = 5\nwhile i < 3 do\nblock 1, 1, 1\nendwhile\nblock 1, 1, 1", 1),
        ("i = 5\ndo\nblock 1, 1, 1\ni = i + 1\nwhile i < 7", 2),
        ("i = 5\nrepeat\nblock 1, 1, 1\ni = i + 1\nuntil i > 5", 1),
        ("for i = 1 to 4 step 2\nblock 1, 1, 1\nnext i", 2),
    ] {
        assert_eq!(model(script).len(), count, "{script}");
    }
    assert!(stop("while a < 3 do\nblock 1, 1, 1\nendwhile").ends_with("dynamic loop condition"));
}

#[test]
fn a_jump_out_of_nested_blocks_goes_past_what_lies_between() {
    let script =
        "for i = 1 to 3\nif i > 1 then\nblock 1, 1, 1\nif i = 2 then\ngoto 10\nendif\nblock 2, 1, 1\nendif\nblock 3, 1, 1\n10:\nnext i";
    // The first round draws the third block, the second only the first, and the last all three.
    assert_eq!(model(script).len(), 1 + 1 + 3);
    let script = "if a > 2 then\nblock 1, 1, 1\nif flag then goto 10\nblock 2, 1, 1\nendif\nblock 3, 1, 1\n10:\nblock 4, 1, 1";
    let forms = model(script);
    let when = |i: usize| forms[i]["visible"].as_str().unwrap_or("1").to_owned();
    assert_eq!(forms.len(), 4);
    assert!(when(0).contains("Width") && !when(0).contains("Flag"));
    assert!(when(1).contains("Flag") && when(2).contains("Flag"));
    assert_eq!(when(3), "1");
}

#[test]
fn numbers_and_text_follow_the_language() {
    for (formula, value) in [
        ("(-1) mod 4", 3.),
        ("7 mod 4", 3.),
        ("ceil(1.2)", 2.),
        ("lgt(1000)", 3.),
        ("log(exp(2))", 2.),
        ("strlen(\"окно\")", 4.),
        ("strstr(\"door 900\", \"900\")", 6.),
        ("strlen(strsub(\"window\", 2, 3))", 3.),
        ("strlen(strtrim(\"  ab \"))", 2.),
        ("1 + (strtoupper(\"ab\") = \"AB\")", 2.),
        ("strlen(str(\"%.2m\", 1.5))", 4.),
        ("1 + (str(\"%.0mm\", 1.2) = \"1200\")", 2.),
        ("1 + (str(\"%.0\", 3) = \"3\")", 2.),
        ("1 + (str(\"%~\", 3) = \"3\")", 2.),
        ("1 + (str(\"%~0.\", 2.4) = \"2\")", 2.),
        ("1 + (str(\"%.1dm\", 1.25) = \"12.5\")", 2.),
        ("1 + (str(12.345, 8, 2) = \"   12.35\")", 2.),
        ("1 + (\"text\" = 1)", 1.),
    ] {
        near(size("", formula) / 1000., value, 1e-9);
    }
    let setup = "n = split(\"%.2mm\", \"%s %n %s\", flags, digits, unit)";
    near(size(setup, "n") / 1000., 3., 0.);
    near(size(setup, "digits + 10 * (unit = \"mm\")") / 1000., 10.2, 1e-9);
    near(size("n = split(\"abc\", \"%n\", x)\nx = 5", "n + x") / 1000., 5., 0.);
    // A request for the units is answered as in a project in millimetres.
    near(size("n = request(\"Linear_dimension\", \"\", form)", "n + strlen(str(form, 0.25))") / 1000., 4., 0.);
}

#[test]
fn a_text_the_inputs_choose_is_no_obstacle_until_it_is_compared() {
    let chosen = "if flag then\ntitle = \"wide\"\nelse\ntitle = \"narrow\"\nendif\n";
    assert_eq!(model(&format!("{chosen}block a, 1, 1")).len(), 1);
    let drawn = run_in("GSYM", "3DSC", &format!("{chosen}if title = \"wide\" then\nblock a, 1, 1\nendif")).unwrap();
    // Each answer is drawn on its own, so the input goes on choosing.
    assert_eq!(drawn.forms.len(), 1);
    assert_eq!(drawn.forms[0]["visible"], "Flag");
    assert!(drawn.needs.is_empty() || drawn.needs == ["Flag"]);
    let written = run_in("GSYM", "2DSC", "text2 0, 0, str(\"%.2m\", a)\nline2 0, 0, a, 0").unwrap();
    assert_eq!(written.symbols.len(), 1);
}

#[test]
fn the_buffer_gives_its_values_inside_formulas() {
    near(size("put 2, 3, 4", "get(1) + 10 * get(1)") / 1000., 32., 0.);
    near(size("put 2, 7, 4\nm = max(get(nsp))", "m + nsp") / 1000., 7., 0.);
}

#[test]
fn an_input_may_choose_how_many_values_the_buffer_holds() {
    let bevelled = "put 0, 0, 1, a, 0, 1\nif flag then\nput a, 1, 1, a / 2, 2, 1\nelse\nput a, 2, 1\nendif\nput 0, 2, 1, 0, 0, -1\n";
    let drawn = plan(&format!("{bevelled}poly2_ nsp / 3, 1, get(nsp)"));
    let corners: Vec<_> = drawn.iter().map(|s| s["line"].as_array().or(s["fill"].as_array()).map_or(0, Vec::len)).collect();
    let seen: Vec<_> = drawn.iter().map(|s| s["visible"].as_str().unwrap_or_default()).collect();
    assert_eq!((drawn.len(), seen[0], seen[1]), (2, "Flag", "not(Flag)"), "{drawn:?}");
    assert_eq!(corners[0], corners[1] + 1);
    // What is read of it is a number the input chooses, and what is left over is one buffer again.
    let read = "last = 0\nfor i = 1 to nsp / 3\nx = get(1)\ny = get(1)\ns = get(1)\nlast = last + x\nnext i";
    let forms = model(&format!("{bevelled}n = nsp\n{read}\nblock n, last, nsp + 1"));
    assert_eq!(forms.len(), 1);
    let sizes = serde_json::to_string(&forms[0]["profile"]).unwrap();
    assert!(sizes.contains("if(Flag,18,15)") || sizes.contains("if(Flag,18000,15000)"), "{sizes}");
    // Inside the arm of the same input there is nothing to choose.
    let known = model(&format!("{bevelled}if flag then\nn = nsp\nelse\nn = 1\nendif\nif flag then\nblock get(1) + nsp, 1, 1\nendif"));
    assert_eq!(known.len(), 1);
}

#[test]
fn a_plan_outline_draws_the_edges_its_marks_say() {
    let lines = |script: &str| -> Vec<Vec<[f64; 2]>> {
        let point = |p: &Value| [0, 1].map(|i| p[i].as_str().unwrap().parse::<f64>().unwrap());
        plan(script).iter().map(|s| s["line"].as_array().unwrap().iter().map(point).collect()).collect()
    };
    let (o, x, xy, y) = ([0., 0.], [2000., 0.], [2000., 1000.], [0., 1000.]);
    // The mark of a corner is that of the edge that leaves it.
    assert_eq!(lines("poly2_ 5, 1, 0, 0, 1, 2, 0, 0, 2, 1, 1, 0, 1, 1, 0, 0, -1"), [vec![o, x], vec![xy, y, o]]);
    // Nothing goes back to the start unless it is asked for.
    assert_eq!(lines("poly2 4, 1, 0, 0, 2, 0, 2, 1, 0, 1"), [vec![o, x, xy, y]]);
    assert_eq!(lines("poly2 4, 5, 0, 0, 2, 0, 2, 1, 0, 1"), [vec![o, x, xy, y, o]]);
    // A fill without its contour is all there is to see. The paper's only hides what is under it.
    let filled = plan("fill 64\npoly2 4, 2, 0, 0, 2, 0, 2, 1, 0, 1");
    assert_eq!(filled[0]["fill"]["rings"][0].as_array().unwrap().len(), 4);
    for script in ["fill 65\npoly2 4, 2, 0, 0, 2, 0, 2, 1, 0, 1", "poly2 4, 2, 0, 0, 2, 0, 2, 1, 0, 1"] {
        assert!(matches!(plan(script).as_slice(), [only] if only["mask"] == true && only["line"].is_null()), "{script}");
    }
    // An outline without area has only the lines it has.
    assert_eq!(lines("poly2_ 3, 1, 0, 0, 1, 2, 0, 1, 0, 0, -1"), [vec![o, x, o]]);
    assert!(model("prism_ 4, 1, 0, 0, 15, 1, 0, 15, 1, 0, 15, 0, 0, -1").is_empty());
}

#[test]
fn an_arc_of_a_plan_outline_may_follow_the_inputs() {
    for arc in ["0, a, 1001", "a, 90 * a, 2001", "a, a, 900,\n0, a, 3001", "a, 0, 900,\n0, 90 * a, 4001"] {
        let rows = arc.matches(',').count() / 2 + 3;
        let drawn = run_in("GSYM", "2DSC", &format!("poly2_ {rows}, 5, 0, 0, 1, a, 0, 1, {arc}, -1, 0, 1")).unwrap();
        assert!(drawn.needs.is_empty(), "{arc}: {:?}", drawn.needs);
        let corners: usize = drawn.symbols.iter().map(|mark| mark["line"].as_array().unwrap().len()).sum();
        assert!(corners > 24, "{arc}: {corners}");
    }
}

#[test]
fn the_axes_know_how_many_they_are() {
    near(size("addx 1\nrotz 90\nn = ntr()\ndel ntr()", "n + ntr()") / 1000., 2., 0.);
    let drawn = run_in("GSYM", "3DSC", "addx 1\ndel 3\nblock 1, 1, 1").unwrap();
    assert_eq!(drawn.forms[0]["profile"][0], json!(["0", "0"]));
    assert!(drawn.issues.iter().any(|i| i == "more axes deleted than were moved"));
}

#[test]
fn a_body_of_faces_is_a_solid_when_they_close_it() {
    let points = "vert 0, 0, 0\nvert 1, 0, 0\nvert 0, 1, 0\nvert 0, 0, 1\n";
    let edges = "edge 1, 2, -1, -1, 0\nedge 2, 3, -1, -1, 0\nedge 3, 1, -1, -1, 0\nedge 1, 4, -1, -1, 0\nedge 2, 4, -1, -1, 0\nedge 3, 4, -1, -1, 0\n";
    let faces = "pgon 3, 0, 0, -3, -2, -1\npgon 3, 0, 0, 1, 5, -4\npgon 3, 0, 0, 2, 6, -5\n";
    let whole = model(&format!("{points}{edges}{faces}pgon 3, 0, 0, 3, 4, -6\nbody -1"));
    assert_eq!(whole.len(), 1);
    near(volume(&whole[0]), 1. / 6., 1e-9);
    let open = model(&format!("{points}{edges}{faces}body -1"));
    assert_eq!(open[0]["allow_surface"], true);
    assert_eq!(faces_of(&open[0]).len(), 3);
    // A texture given with a face changes nothing of its shape.
    let mapped = model(&format!("{points}{edges}{faces}pgon{{2}} 3, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 3, 4, -6\nbody -1"));
    near(volume(&mapped[0]), 1. / 6., 1e-9);
    let holed = model("plane_ 8, 0, 0, 0, 1, 4, 0, 0, 1, 4, 4, 0, 1, 0, 4, 0, -1, 1, 1, 0, 1, 1, 2, 0, 1, 2, 2, 0, 1, 2, 1, 0, -1");
    near(area(&holed[0]), 15., 1e-9);
    assert!(stop("vert 0, 0, 0\nedge 1, 2, -1, -1, 0").ends_with("missing point or edge of a face"));
}

#[test]
fn turned_and_swept_bodies_keep_their_size() {
    let pi = std::f64::consts::PI;
    // A closed one is a native body that follows its input, and an open one a surface.
    let solid = model("revolve 4, 360, 63, 0, 0, 0, 0, a, 0, 2, a, 0, 2, 0, 0");
    assert!(solid[0].get("mesh").is_none() && solid[0]["axis"].is_array());
    let open = model("revolve 2, 360, 0, 0, 1, 0, 2, 1, 0");
    near(area(&open[0]), 4. * pi, 0.01);
    assert_eq!(open[0]["allow_surface"], true);
    assert!(model("revolve 2, 360, 0, 0, a, 0, 2, a, 0")[0].get("mesh").is_none());
    let ball = model("ellips 1, 1");
    assert!(ball[0]["axis"].is_array());
    near(volume(&model("pyramid 4, 3, 15, 0, 0, 15, 2, 0, 15, 2, 2, 15, 0, 2, 15")[0]), 4., 1e-6);
    // Along a straight path a sweep and a tube both hold what the section's prism does.
    let section = "0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0";
    let sweep = model(&format!("sweep 4, 2, 0, 1, 63, {section}, 0, 0, 0, 0, 0, 3"));
    near(volume(&sweep[0]), 3., 1e-6);
    let tapered = model(&format!("sweep 4, 2, 0, 0.5, 63, {section}, 0, 0, 0, 0, 0, 3"));
    assert!(volume(&tapered[0]) < 3.);
}

#[test]
fn the_corners_of_a_body_may_follow_the_inputs() {
    // A pyramid, a leaning prism, a surface of revolution, a sweep, a mitred tube, a patch and a body of faces.
    let edges = "edge 1,2,-1,-1\nedge 2,3,-1,-1\nedge 3,1,-1,-1\nedge 1,4,-1,-1\nedge 2,4,-1,-1\nedge 3,4,-1,-1";
    let sides = "pgon 3,0,0,-3,-2,-1\npgon 3,0,0,1,5,-4\npgon 3,0,0,2,6,-5\npgon 3,0,0,3,4,-6\nbody -1";
    let faces = format!("vert 0,0,0\nvert a,0,0\nvert 0,a,0\nvert 0,0,a\n{edges}\n{sides}");
    for (script, open) in [
        ("pyramid 4, a, 15, 0,0,15, a,0,15, a,a,15, 0,a,15", false),
        ("resol 12\nrevolve 3, 360, 3, 0,a,0, 1,a,0, 2,a/2,0", false),
        ("sweep 4, 3, 0, 1, 63, 0,0,0, 0.1,0,0, 0.1,0.1,0, 0,0.1,0, 0,0,0, 0,0,a, a,0,2*a", false),
        ("coons 2, 2, 0, 0,0,0, a,0,0, 0,a,0, a,a,1, 0,0,0, 0,a,0, a,0,0, a,a,1", true),
        (faces.as_str(), false),
    ] {
        let found = run_in("GSYM", "3DSC", script).unwrap_or_else(|why| panic!("{why}: {script}"));
        assert!(found.needs.is_empty(), "{script} holds {:?}", found.needs);
        let [form] = found.forms.as_slice() else { panic!("one body: {script}") };
        assert_eq!(form.get("allow_surface").is_some(), open, "{script}");
        let corners = form.to_string();
        assert!(corners.contains("Width") || corners.contains("Value_"), "{script}: {corners}");
    }
}

#[test]
fn a_prism_without_its_sides_encloses_nothing() {
    let marked = |script: &str| model(script)[0].get("no_volume").is_some();
    assert!(!marked("prism_ 4, 0.02, 0,0,15, a,0,15, a,a,13, 0,a,15"));
    // A pane shows its two faces alone.
    assert!(marked("prism_ 4, 0.02, 0,0,5, a,0,5, a,a,5, 0,a,5"));
    // A centre is no edge, and neither is the way back to the start.
    assert!(!marked("prism_ 6, 0.02, 0,0,15, a,0,15, a,a,15, a/2,a,900, 0,a,4015, 0,0,-1"));
    assert!(marked("prism_ 6, 0.02, 0,0,15, a,0,15, a,a,15, a/2,a,900, 0,a,3005, 0,0,-1"));
    assert!(!marked("prism 4, 0.02, 0,0, a,0, a,a, 0,a"));
}

#[test]
fn surfaces_between_lines_meet_them() {
    let flat = model("ruled 2, 16, 0, 0, 0, 2, 0, 0, 0, 0, 3, 2, 0, 3");
    near(area(&flat[0]), 6., 1e-9);
    let patch = model("coons 2, 2, 64, 0, 0, 0, 2, 0, 0, 0, 3, 0, 2, 3, 0, 0, 0, 0, 0, 3, 0, 2, 0, 0, 2, 3, 0");
    near(area(&patch[0]), 6., 1e-9);
    let sheet = model("rect a, 2");
    assert_eq!(
        (sheet[0]["from"].clone(), sheet[0]["to"].clone(), sheet[0]["allow_surface"].clone()),
        (json!("0"), json!("0"), json!(true))
    );
}

#[test]
fn a_tube_arm_reaches_from_the_axis_it_leaves() {
    for script in ["armc 1, 0.5, 3, 0, 0, 45", "arme 3, 1, 0.5, 2, 0"] {
        let drawn = run_in("GSYM", "3DSC", script).unwrap();
        assert_eq!(drawn.forms.len(), 1, "{script}");
        assert!(drawn.issues.iter().any(|i| i.starts_with("tube arm")));
    }
}

#[test]
fn a_contour_goes_on_from_its_last_point() {
    let whole = |script: &str| plan(script)[0].clone();
    let expected = whole("poly2_ 4, 1, 0, 0, 1, 2, 0, 1, 2, 3, 1, 0, 3, 1");
    for script in [
        "poly2_ 4, 1, 0, 0, 1, 2, 0, 101, 0, 3, 101, -2, 0, 101",
        "poly2_ 4, 1, 0, 0, 1, 2, 0, 201, 3, 90, 201, 2, 180, 201",
        "poly2_ 5, 1, 0, 0, 1, 2, 0, 1, 2, 3, 1, 0, 3, 1, 0, 0, 701",
    ] {
        let text = |v: &Value| v.to_string().replace("-0\"", "0\"");
        assert_eq!(text(&whole(script)), text(&expected), "{script}");
    }
    let dynamic = whole("poly2_ 4, 1, 0, 0, 1, a, 0, 101, 0, 3, 101, -a, 0, 101");
    assert!(dynamic.to_string().contains("Width"));
}

#[test]
fn only_a_part_that_belongs_in_a_wall_misses_the_wall() {
    let script = "block 1 + wall_thickness, 1, 1";
    assert_eq!(run_in("GSYM", "3DSC", script).unwrap().forms.len(), 1);
    assert!(run_in("RSYM", "3DSC", script).err().unwrap().ends_with("unknown variable wall_thickness"));
}

#[test]
fn what_is_only_shown_does_not_stop_a_script() {
    for line in [
        "text 0.1, 0, \"mark\"",
        "light 1, 1, 1, 1",
        "define material \"m\" 2, 1, 0, 0",
        "toler 0.01",
        "paragraph \"p\" 1, 0, 0, 0, 1\n\"text\"\nendparagraph",
    ] {
        assert_eq!(model(&format!("{line}\nblock 1, 1, 1")).len(), 1, "{line}");
    }
    assert_eq!(model("block 1,\n1, 1,").len(), 1);
}

#[test]
fn the_inputs_choose_a_cell_of_a_list() {
    let wide = |script: &str| model(script)[0]["profile"].to_string();
    // Read: each cell the index may come to, under the test that it does.
    let read = wide("dim x[3]\nx[1] = 1\nx[2] = 2\nx[3] = 3\ni = 1\nif flag then i = 3\nblock x[i], 1, 1");
    assert!(read.contains("if((if(Flag,3,1))=(1),1,3)"), "{read}");
    // An index of its own: any cell there is.
    let any = wide("dim x[2]\nx[1] = 1\nx[2] = 2\nblock x[int(a)], 1, 1");
    assert!(any.contains("rounddown") && any.contains("=(1),1,2)"), "{any}");
    // Written: the cell the index gives is the new one, the others stay.
    let script = "dim x[2]\nx[1] = 5\nx[2] = 6\ni = 1\nif flag then i = 2\nx[i] = 9\n";
    let (first, last) = (wide(&format!("{script}block x[1], 1, 1")), wide(&format!("{script}block x[2], 1, 1")));
    assert!(first.contains("=(1),9,5)") && !first.contains('6'), "{first}");
    assert!(last.contains("=(2),9,6)") && !last.contains('5'), "{last}");
    // A cell of the same value whichever it is needs no test.
    assert_eq!(wide("dim x[2]\nx[1] = 4\nx[2] = 4\ni = 1\nif flag then i = 2\nblock x[i], 1, 1"), wide("block 4, 1, 1"));
    // Entries of a dictionary, as whole ones and by their fields.
    let entries = "dict d\nd.p[1].x = 1\nd.p[2].x = 2\ni = 1\nif flag then i = 2\n";
    for rest in ["block d.p[i].x, 1, 1", "dict e\ne.q = d.p[i]\nblock e.q.x, 1, 1", "d.p[i].x = 2\nblock d.p[1].x, 1, 1"] {
        let found = wide(&format!("{entries}{rest}"));
        assert!(found.contains("if((if(Flag,2,1))=(1),"), "{rest}: {found}");
    }
}

#[test]
fn a_list_is_as_long_as_the_inputs_make_it() {
    let script = "dim x[]\nx[1] = 1\ni = 1\nif flag then i = 2\nx[i] = 3\n";
    let count = |script: &str| model(&format!("{script}for k = 1 to vardim1(x)\nblock 1, 1, x[k]\nnext k"));
    let two = count(script);
    assert_eq!((two.len(), &two[0]["visible"]), (2, &Value::Null));
    assert!(two[1]["visible"].to_string().contains("Flag"), "{}", two[1]);
    // With every cell it may reach there already it is as long as it was, and a cell written for certain counts.
    assert_eq!(count("dim x[]\nx[1] = 1\nx[2] = 1\ni = 1\nif flag then i = 2\nx[i] = 3\n")[1]["visible"], Value::Null);
    assert_eq!(count(&format!("{script}x[3] = 1\n"))[2]["visible"], Value::Null);
}

#[test]
fn a_cutting_shape_may_narrow_to_a_point_or_an_edge() {
    let cut = |shape: &str| {
        let forms = model(&format!("cutform 4, {shape}, 0, 0, 7, a, 0, 7, a, 2, 7, 0, 2, 7\nblock 5, 5, 1\ncutend"));
        let void = forms.iter().find(|f| f["void"] == true).unwrap().clone();
        assert_eq!(void["cuts"], "forms", "{shape}");
        void
    };
    // Half of the way to a point, which is three metres off.
    let point = cut("2, 1 + 2, 2, 1, 2, 1.5");
    assert_eq!((&point["from"], &point["to"]), (&json!("0"), &json!("1000")), "{point}");
    assert_eq!(point["top"][0]["start"], json!(["1000", "500"]), "{point}");
    assert!(point["top"][0]["end"].to_string().contains("Width"));
    // An arch narrows to a smaller one, however wide it is.
    let arch = "cutform 5, 2, 1 + 2, 0, 0, 2, 1, -a, 0, 7, -a, 1, 7, 0, 1, 907, a, 1, 3007, a, 0, 7\nblock 5, 5, 1\ncutend";
    let forms = model(arch);
    let [low, high] = ["sketch", "top"].map(|key| forms.iter().find(|f| f["void"] == true).unwrap()[key].clone());
    assert_eq!(low.as_array().map(Vec::len), Some(5), "{low}");
    for ring in [&low, &high] {
        assert_eq!([&ring[1]["turn"], &ring[2]["turn"]], [&json!(-90.), &json!(-90.)], "{ring}");
    }
    let over = low[2]["start"][1].as_str().unwrap();
    assert_eq!(algebra::together(over, -1., "((1)+((Width / 1000)))*(1000)"), Some(0.), "{over}");
    assert!(stop(&arch.replacen("2, 1 + 2", "3, 1 + 2", 1)).ends_with("tapered cutting shape"));
    // To an edge along the Y axis: only X narrows.
    let edge = cut("3, 1 + 2, 0.5, 1, 2, 1");
    assert_eq!(edge["top"][0]["start"], json!(["250", "0"]), "{edge}");
    // All the way it ends just short of nothing.
    assert_eq!(cut("2, 1 + 2, 0.5, 1, 2, 0")["to"], "1999.8");
    // The other way from there it has no end, and only widens.
    let open = cut("2, 1 + 2 + 16, 0, 0, 2, 1");
    assert_eq!((&open["from"], &open["to"], &open["sketch"][1]["end"][1]), (&json!("-10000"), &json!("1000"), &json!("12000")), "{open}");
    let down = cut("2, 1 + 2 + 16, 0, 0, -2, 1");
    assert_eq!((&down["from"], &down["to"], &down["top"][1]["end"][1]), (&json!("-1000"), &json!("10000"), &json!("12000")), "{down}");
    assert!(
        stop("cutform 4, 2, 1 + 2, 0, 0, 1, 2, 0, 0, 7, a, 0, 7, a, 2, 7, 0, 2, 7\nblock 5, 5, 1\ncutend")
            .ends_with("invalid cutting shape")
    );
}

#[test]
fn the_inputs_choose_how_often_a_loop_goes_round() {
    let seen = |script: &str| -> Vec<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
        model(script).iter().map(|f| (text(&f["to"]), text(&f["visible"]))).collect()
    };
    let shown = |to: &str, test: &str| (to.to_owned(), test.to_owned());
    // From one of two starts, down to one of two ends, and past both.
    let from = seen("n = 2\nif flag then n = 1\nfor i = n to 3\nblock 1, 1, i\nnext i");
    assert_eq!(from, [shown("1000", "(if(Flag,1,2))<=(1)"), shown("2000", ""), shown("3000", "")]);
    let down = seen("n = 2\nif flag then n = 1\nfor i = 3 to n step -1\nblock 1, 1, i\nnext i");
    assert_eq!(down, [shown("3000", ""), shown("2000", ""), shown("1000", "(if(Flag,1,2))<=(1)")]);
    let after = seen("n = 0\nif flag then n = 2\nfor i = 1 to n\nnext i\nblock 1, 1, i");
    assert_eq!(after, [shown("max(0,(max((if(Flag,2,0))+(1),1))*1000)", "")]);
    // As many as the list has.
    let script = "dim x[]\nx[1] = 1\nif flag then x[2] = 2\nfor k = 1 to vardim1(x)\nblock 1, 1, x[k]\nnext k";
    assert_eq!(seen(script).len(), 2);
    assert_eq!(seen(script)[0].1, "");
    assert!(seen(script)[1].1.contains("Flag"));
}

#[test]
fn groups_have_in_common_what_native_voids_leave() {
    let group = |name: &str, body: &str| format!("group \"{name}\"\n{body}\nendgroup\n");
    let (a, c) = (group("a", "block 2, 2, 2"), group("c", "block 1, 1, 1\naddx 5\nblock 1, 1, 1\ndel 1"));
    let holed = group("c", "cutplane 1, 1, 1, 0\nblock 1, 1, 1\ncutend");
    let made = |setup: &str, expression: &str| model(&format!("{setup}placegroup {expression}"));
    let count = |forms: &[Value], key: &str| forms.iter().filter(|f| f.get(key).is_some()).count();
    // One copy for each body it is to share, which leaves only what is inside of it.
    let common = made(&format!("{a}{c}"), "isectgroup(\"a\", \"c\")");
    assert_eq!((common.len(), count(&common, "void"), count(&common, "inside")), (4, 2, 2));
    assert_ne!(common[1]["cut_groups"], common[3]["cut_groups"]);
    // The voids of what it shares cut it too.
    let less = made(&format!("{a}{holed}"), "isectgroup(\"a\", \"c\")");
    assert_eq!((less.len(), count(&less, "void"), count(&less, "inside")), (3, 2, 1));
    // Less a cut body: without the whole of it, and with what was cut off it.
    let rest = made(&format!("{a}{holed}"), "subgroup(\"a\", \"c\")");
    assert_eq!((rest.len(), count(&rest, "void"), count(&rest, "inside")), (5, 3, 2));
    // A shape that leaves what it encloses, and one that is there for some inputs alone.
    let shape = model("cutform 4, 1, 1 + 2 + 32, 0, 0, 1, 1, 0, 0, 7, 1, 0, 7, 1, 1, 7, 0, 1, 7\nblock 2, 2, 2\ncutend");
    assert_eq!(count(&shape, "inside"), 1);
    let some = format!("{a}group \"c\"\nif flag then\nblock 1, 1, 1\nendif\nendgroup\n");
    assert_eq!(made(&some, "isectgroup(\"a\", \"c\")")[0]["visible"], "Flag");
}

#[test]
fn a_branch_knows_what_its_test_says_of_other_formulas() {
    let shared = Shared::default();
    let known = |test: &str, formula: &str| cases::settled(&shared, &Some(test.to_owned()), formula);
    assert_eq!(known("(Width)>(2)", "(1)+((Width)>(1))"), Some(2.));
    assert_eq!(known("(Width)>(2)", "((Width)*(1000))<=(2000)"), Some(0.));
    assert_eq!(known("(Width)>(2)", "(Width)>(3)"), None);
    assert_eq!(known("and((Rows)=(3),not(Flag))", "if(or(Flag,(Rows)<(2)),7,(Rows)>(2))"), Some(1.));
    assert_eq!(known("(Width)>(Depth)", "((Depth)-(Width))>=(0)"), Some(0.));
    assert_eq!(known("Flag", "(Width)>(2)"), None);
    assert_eq!(known("(Width)>(2)", "Width"), None);
    assert_eq!(known("(Rows)=(3)", "(Rows)*(2)"), None);
    // A choice between two is never a third, whatever the inputs.
    assert_eq!(cases::settled(&shared, &None, "(if((Width)>(2),1,5))=(7)"), Some(0.));
    assert_eq!(known("Flag", "if((Width)>(2),4,4)"), Some(4.));
    // One kept in bounds never gets past them, whatever is made of it.
    let kept = "if(((Width / 1000))<(0.2),0.2,(Width / 1000))";
    assert_eq!(cases::settled(&shared, &None, &format!("(({kept})/(2))<(0.0001)")), Some(0.));
    assert_eq!(cases::settled(&shared, &None, &format!("if((max({kept},1))>(0.5),3,Width)")), Some(3.));
    assert_eq!(cases::settled(&shared, &None, &format!("((0)-({kept}))>=(0)")), Some(0.));
    assert_eq!(cases::settled(&shared, &None, "(1)/(if((Width)>(3),3,Width))=(0)"), None);
    for open in [format!("(({kept})/(2))<(0.2)"), "(if((Width)<(3),Width,3))>(1)".into(), "(if((Width)<(3),Depth,3))<(1)".into()] {
        assert_eq!(cases::settled(&shared, &None, &open), None, "{open}");
    }
    let bent = format!("(sqrt((({kept})+(1))^(2)))-(0.5)");
    assert_eq!(cases::settled(&shared, &None, &format!("(abs({bent}))>(0.001)")), Some(1.));
    // The same length by two ways is one length.
    let same = "(sqrt(((((Width)/(2))+((Width)/(2)))-(0.1))^(2)))";
    assert_eq!(algebra::together(same, -1., "sqrt(((Width)+(-0.1))^(2))"), Some(0.));
    assert_eq!(algebra::together(same, -1., "sqrt(((Width)+(0.1))^(2))"), None);
    let shapes = model("shape = 2\nif a < 1 then shape = 1\nif shape = 7 then\nsphere a / 0\nendif\nblock 2, 1, 1");
    assert_eq!(shapes, model("block 2, 1, 1"));
    // As many axes to take back as the inputs moved.
    let steps = model("n = 1 + (a > 2)\nfor i = 1 to n\naddx 1\nblock 1, 1, 1\nnext i\ndel n\nblock 2, 1, 1");
    let whole = model("block 2, 1, 1");
    assert_eq!((steps.len(), &steps[2]), (3, &whole[0]));
    let counted = model("if flag then addx 1\ndel ntr()\nblock 2, 1, 1");
    assert_eq!(counted, whole);
    // An arm that cannot be is no part of the object.
    let arms = model("if flag then\nblock 2, 1, 1\nif not(flag) then\nsphere a / 0\nendif\nendif");
    assert_eq!(arms.len(), 1);
    // The script is over where a subroutine at its end is.
    assert_eq!(model("gosub \"draw\"\nblock 1, 1, 1\nend\n\"draw\":\nblock 2, 1, 1"), whole);
}

#[test]
fn a_loop_as_long_as_the_inputs_say_is_an_array() {
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    let row = |form: &Value| form["repeat"][0].as_array().map(|row| row.iter().map(&text).collect::<Vec<_>>()).unwrap_or_default();
    // Seats side by side, as many as the width takes.
    let made = model("n = int(a / 0.5)\nfor i = 1 to n\naddx 0.5 * (i - 1)\nblock 0.4, 1, 1\ndel 1\nnext i\nblock n, 1, 1");
    assert_eq!(made.len(), 2);
    let seat = row(&made[0]);
    assert_eq!(&seat[1..], ["500", "0", "0"]);
    assert!(seat[0].starts_with("max(1,min(256,") && seat[0].contains("Width"), "{}", seat[0]);
    assert!(text(&made[0]["visible"]).contains("Width"));
    assert_eq!(made[0]["profile"], model("block 0.4, 1, 1")[0]["profile"]);
    assert!(made[1].get("repeat").is_none());
    // A step the inputs size, upwards on a plane that stands, and what counts along.
    let up =
        model("n = int(a / 0.5)\nk = 7\nfor i = 1 to n\nk = k + 2\naddz i * a / n\nrotx 90\nblock 0.4, 1, 1\ndel 2\nnext i\nblock k, i, 1");
    assert_eq!((row(&up[0])[1].as_str(), row(&up[0])[2].as_str()), ("0", "0"));
    assert!(row(&up[0])[0].starts_with("if(abs(") && row(&up[0])[3].contains("Width"), "{:?}", row(&up[0]));
    let sides = up[1]["profile"].to_string();
    assert!(sides.contains("if(") && !sides.contains("Loop_"), "{sides}");
    // Turned by an input, each moves along the object's own axes.
    let turned = model("for i = 1 to int(a / 0.5)\naddx i\nroty a * 10\nblock 0.4, 1, 1\ndel 2\nnext i");
    assert_eq!(&row(&turned[0])[1..], ["1000", "0", "0"]);
    let about = model("addx 3\nroty a * 10\nfor i = 1 to int(a / 0.5)\naddx i\nblock 0.4, 1, 1\ndel 1\nnext i");
    let far = row(&about[0]);
    assert!(far[1].contains("cos(") && far[3].contains("sin(") && far[2] == "0", "{far:?}");
    let wide = model("mulx a\nfor i = 1 to int(a / 0.5)\naddx i\nblock 0.4, 1, 1\ndel 1\nnext i");
    assert!(row(&wide[0])[1].contains("Width"), "{:?}", row(&wide[0]));
    // One of a few starts is as good, and a loop that never goes round draws nothing.
    let from = model("k = 2\nif flag then k = 1\nfor i = k to int(a / 0.5) + 1\naddx i\nblock 0.4, 1, 1\ndel 1\nnext i");
    assert_eq!((from.len(), row(&from[0]).len(), row(&from[1])[1].as_str()), (2, 0, "1000"));
    assert!(text(&from[0]["visible"]).contains("Flag"));
    // The same on the plan.
    let marks = plan(
        "n = int(a / 0.5)\nfor i = 1 to n\nadd2 a / n * (i - 1), 0\nline2 0, 0, 0, 1\ncircle2 0.2, 0.5, 0.1\ndel 1\nnext i\nline2 0, 0, 1, 1",
    );
    assert_eq!(marks.len(), 3);
    assert_eq!((marks[0]["line"].clone(), marks[1]["arc"]["centre"].clone()), (json!([["0", "0"], ["0", "1000"]]), json!(["200", "500"])));
    for mark in &marks[..2] {
        let step = row(mark);
        assert!(step.len() == 3 && step[1].contains("Width") && step[2] == "0" && step[0].starts_with("if(abs("), "{step:?}");
    }
    assert!(marks[2].get("repeat").is_none());
    // What no straight line says is up to the inputs still.
    for body in ["addx i * i", "addx 1 / i", "addx i * a * i", "addx sin(i)", "if i = 1 then addx 1 else addx i"] {
        let script = format!("for i = 1 to int(a / 0.5)\n{body}\nblock 0.4, 1, 1\ndel 1\nnext i");
        assert!(stop(&script).ends_with("dynamic loop bound"), "{body}: {}", stop(&script));
    }
    for body in ["block i, 1, 1", "block 1, 1, 1\naddx 1", "k = k * 2\nblock k, 1, 1", "k = i - k\nblock 1, 1, k"] {
        let script = format!("k = 1\nfor i = 1 to int(a / 0.5)\n{body}\nnext i");
        assert!(stop(&script).ends_with("dynamic loop bound"), "{body}: {}", stop(&script));
    }
}

/// A part with the surfaces `wood` and `metal`, as the object its model script makes.
fn painted(script: &str) -> (Value, Vec<String>) {
    let entry = Entry { path: "Part.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    for (name, index) in [("wood", "12"), ("metal", "45")] {
        scripts.constant(name.into(), index.into()).unwrap();
        scripts.named.insert(name.into(), source::MATERIAL);
    }
    scripts.by_role.insert("3DSC".into(), script.into());
    let (mut b, mut issues) = (Builder::new(), Vec::new());
    b.shared.on = true;
    b.data["name"] = json!("Part");
    b.input("Flag", "yesno", json!(true)).unwrap();
    b.vars.insert("flag".into(), "Flag".into());
    b.vars.values.extend(scripts.constants.clone());
    b.attributes(&scripts);
    let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
    (b.finish().unwrap(), issues)
}

/// The material of each body, a choice among several as its formula.
fn coats(object: &Value) -> Vec<String> {
    let locals = object["locals"].as_array().cloned().unwrap_or_default();
    let choice = |name: &str| {
        let local = locals.iter().find(|local| local["name"] == name)?;
        assert_eq!(local["kind"], "material", "{local}");
        local["formula"].as_str().map(str::to_owned)
    };
    let own = |form: &Value| form["material"].as_str().map(|name| choice(name).unwrap_or_else(|| name.to_owned())).unwrap();
    object["forms"].as_array().unwrap().iter().map(own).collect()
}

#[test]
fn a_body_has_the_surface_the_inputs_give_it() {
    let (object, issues) = painted(
        "dim mats[2]\nmats[1] = wood\nmats[2] = metal\nother = wood\nif flag then other = metal\nmaterial wood\nblock 1, 1, 1\n\
         material other\nblock 1, 1, 1\nmaterial mats[2]\nblock 1, 1, 1\nset material 0\nblock 1, 1, 1\n\
         if flag then\nmaterial metal\nendif\nblock 1, 1, 1\n\
         cprism_ wood, wood, wood, 4, 1, 0,0,15, 1,0,15, 1,1,15, 0,1,15\nblock 1, 1, 1\n\
         cprism_ wood, 0, metal, 4, 1, 0,0,15, 1,0,15, 1,1,15, 0,1,15",
    );
    let chosen = "if(Flag,Input_metal,Input_wood)";
    let some = "if(Flag,Input_metal,0)";
    assert_eq!(coats(&object), ["Input_wood", chosen, "Input_metal", "", some, "Input_wood", some, "Input_metal"]);
    let inputs: Vec<_> = object["parameters"].as_array().unwrap().iter().skip(1).cloned().collect();
    assert_eq!(inputs, ["Input_metal", "Input_wood"].map(|name| json!({"name":name,"kind":"material","value":""})));
    assert!(issues.iter().any(|i| i.contains("material requires mapping")), "{issues:?}");
    assert!(issues.iter().any(|i| i.contains("share the surface of its sides")), "{issues:?}");
}

#[test]
fn a_surface_nothing_is_drawn_with_is_no_input() {
    let (object, _) = painted("material metal\nmaterial wood\nif wood > 3 then block 1, 1, 1");
    assert_eq!(coats(&object), ["Input_wood"]);
    assert_eq!(object["parameters"].as_array().map(Vec::len), Some(2));
}

#[test]
fn a_rounded_prism_is_one_body_with_a_round_end() {
    let ring = "0,0,79, 2,0,79, 2,1,79, 0,1,79, 0,0,-1";
    let four = "0,0,79, 2,0,79, 2,1,79, 0,1,79";
    let hollow = "0,0,15, 2,0,15, 2,1,15, 1,1,15, 1,2,15, 0,2,15";
    // Its height, its hill and its outline follow the inputs.
    for (script, height, hill) in [
        (format!("hprism_ 1,2,3,4, 4, 0.5, 0, 0.05, 1, {four}"), "500", "50"),
        (format!("fprism_ 1,2,3,4, 4, 0.5, 0, 0.05, {four}"), "500", "50"),
        (format!("hprism_ 1,2,3,4, 4, a, 0, a/10, 1, {four}"), "Width", "Width"),
        (format!("hprism_ 1,2,3,4, 6, 0.5, 0, 0.05, 1, {hollow}"), "500", "50"),
        ("hprism_ 1,2,3,4, 4, 0.5, 0, 0.05, 1, 0,0,15, a,0,15, a,1,15, 0,1,15".to_owned(), "500", "50"),
    ] {
        let forms = model(&script);
        let [form] = forms.as_slice() else { panic!("{script}: {forms:?}") };
        assert!(form["sketch"][0]["end"][1].as_str().unwrap().contains(height), "{form}");
        assert!(form["end_radius"].as_str().unwrap().contains(hill), "{form}");
        assert_eq!(form["sweep"]["profile"].as_array().unwrap().len(), if script.contains(hollow) { 6 } else { 4 });
    }
    // The section's first direction is the Y axis on the way up.
    let form = &model(&format!("hprism_ 1,2,3,4, 4, 0.5, 0, 0.05, 1, {four}"))[0];
    assert_eq!(form["sweep"]["profile"][0], json!({"start":["0", "0"],"end":["0", "2000"]}));
    // A corner given twice is one.
    let form = &model("hprism_ 1,2,3,4, 6, 0.5, 0, 0.05, 1, 0,0,79, a,0,79, a+0,0,79, a,1,79, 0,1,79, 0,0.0000000000001,79")[0];
    assert_eq!(form["sweep"]["profile"].as_array().unwrap().len(), 4);
    // Without a hill, or with one no round end fits, it is a plain prism.
    for (args, omitted) in [("0.5, 0, 0, 1", false), ("0.5, 30, 0.05, 1", true), ("0.5, 0, 0.6, 1", true), ("2, 0, 0.6, 1", true)] {
        let drawn = run_in("GSYM", "3DSC", &format!("hprism_ 1,2,3,4, 4, {args}, {four}")).unwrap();
        assert_eq!(drawn.issues.iter().any(|i| i.contains("rounded prism edge omitted")), omitted, "{args}");
        assert!(drawn.forms.len() == 1 && drawn.forms[0]["sweep"].is_null(), "{args}");
    }
    assert!(stop(&format!("hprism_ 1,2,3,4, 5, 0.5, 0, 0.05, 1, {ring}")).is_empty());
}

#[test]
fn a_tube_has_the_sides_the_script_asks_for() {
    let tube = "tube 2, 4, 63, 0,0,901, 0.02,360,4001, 0,0,-1,0, 0,0,0,0, 0,0,1,0, 0,0,2,0";
    for (script, sides) in [(tube.to_owned(), json!(36.)), (format!("resol 24/3\n{tube}"), json!(8.))] {
        let forms = model(&script);
        assert!(!forms[0]["sweep"].is_null() && forms[0]["circle_segments"] == sides, "{forms:?}");
    }
}

/// The marks of a plan script.
fn drawn(script: &str) -> (Vec<Value>, Vec<String>) {
    let entry = Entry { path: "Part.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert("2DSC".into(), script.into());
    let (mut b, mut issues) = (Builder::new(), Vec::new());
    b.data["name"] = json!("Part");
    let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
    (b.finish().unwrap()["symbols"].as_array().unwrap().clone(), issues)
}

#[test]
fn a_filled_outline_hides_what_is_under_it() {
    let ring = "0,0,1, 2,0,1, 2,1,1, 0,1,1, 0,0,-1";
    let kinds = |script: &str| {
        let (marks, issues) = drawn(script);
        let kind = |mark: &Value| {
            let kind = ["line", "arc", "fill", "dot"].into_iter().find(|key| !mark[*key].is_null()).unwrap();
            format!("{}{kind}", if mark["mask"] == true { "mask " } else { "" })
        };
        (marks.iter().map(kind).collect::<Vec<_>>(), issues.iter().any(|i| i.contains("without their pattern")))
    };
    assert_eq!(kinds(&format!("fill 65\npoly2_b 5, 7, 19, 19, {ring}")), (vec!["mask fill".into(), "line".into()], false));
    assert_eq!(kinds(&format!("fill 65\npoly2_b{{5}} 5, 2, 0, 0, 19, 19, 0,0,1,0,0,1,0, {ring}")), (vec!["mask fill".into()], false));
    // With no pen behind it, what is under it shows.
    assert_eq!(kinds(&format!("fill 65\npoly2_b 5, 7, 19, 0, {ring}")), (vec!["line".into()], false));
    assert_eq!(kinds(&format!("poly2_b 5, 5, 19, 19, {ring}")), (vec!["line".into()], false));
    // The pattern of another is not known here.
    assert_eq!(kinds(&format!("fill 12\npoly2_b 5, 7, 1, 19, {ring}")), (vec!["mask fill".into(), "line".into()], true));
    assert_eq!(kinds(&format!("fill 12\npoly2_b 5, 2, 1, 19, {ring}")), (vec!["fill".into()], false));
    assert_eq!(kinds("fill 65\npoly2_b 2, 7, 19, 19, 1,1,901, 1,360,4001"), (vec!["mask dot".into(), "arc".into()], false));
}

/// A plan of a part with the line types `edge` and `axis`, the fills `hatch` and `solid` and the pens `ink` and `ground`.
fn styled(script: &str) -> (Value, Vec<String>) {
    let entry = Entry { path: "Part.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    let own = [("edge", "7", source::LINE_STYLE), ("axis", "12", source::LINE_STYLE)];
    for (name, index, kind) in own.into_iter().chain([("hatch", "21", source::FILL_PATTERN), ("solid", "64", source::FILL_PATTERN)]) {
        scripts.constant(name.into(), index.into()).unwrap();
        scripts.named.insert(name.into(), kind);
    }
    for (name, pen) in [("ink", "3"), ("ground", "19")] {
        scripts.constant(name.into(), pen.into()).unwrap();
        scripts.pens.insert(name.into());
    }
    scripts.by_role.insert("2DSC".into(), script.into());
    let (mut b, mut issues) = (Builder::new(), Vec::new());
    b.shared.on = true;
    b.data["name"] = json!("Part");
    b.input("Flag", "yesno", json!(true)).unwrap();
    b.vars.insert("flag".into(), "Flag".into());
    b.vars.values.extend(scripts.constants.clone());
    b.attributes(&scripts);
    b.pens(&scripts, &BTreeSet::new()).unwrap();
    let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
    (b.finish().unwrap(), issues)
}

/// The inputs of `object` of one kind, with their values.
fn named(object: &Value, kind: &str) -> Vec<(String, String)> {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let inputs = object["parameters"].as_array().unwrap().iter().filter(|own| own["kind"] == kind);
    inputs.map(|own| (text(&own["name"]), text(&own["value"]))).collect()
}

#[test]
fn a_line_is_drawn_in_the_line_type_the_inputs_give_it() {
    let line = "line2 0, 0, 1, 0";
    let (object, issues) = styled(&format!(
        "{line}\nline_type edge\n{line}\nother = edge\nif flag then other = axis\nset line_type other\n{line}\ncircle2 0, 0, 1\n\
         line_type 1\n{line}\nif flag then line_type axis\n{line}\nline_type ink\n{line}"
    ));
    let locals = object["locals"].as_array().unwrap();
    let whole = |style: &Value| {
        let local = locals.iter().find(|local| local["name"] == *style && !style.is_null());
        local.map_or_else(|| style.clone(), |local| (assert_eq!(local["kind"], "linestyle"), local["formula"].clone()).1)
    };
    let styles: Vec<_> = object["symbols"].as_array().unwrap().iter().map(|mark| whole(&mark["style"])).collect();
    let chosen = json!("if(Flag,Input_axis,Input_edge)");
    // A pen is no line type.
    let some = json!("if(Flag,Input_axis,0)");
    assert_eq!(styles, [json!(null), json!("Input_edge"), chosen.clone(), chosen, json!(null), some, json!(null)], "{object}");
    assert_eq!(named(&object, "linestyle"), [("Input_axis".into(), String::new()), ("Input_edge".into(), String::new())]);
    assert_eq!(issues.iter().filter(|issue| issue.contains("line_type")).count(), 1, "{issues:?}");
    let (object, issues) = styled(&format!("line_type 1\n{line}\nline_type symb_linetype\n{line}"));
    assert!(named(&object, "linestyle").is_empty() && !issues.iter().any(|issue| issue.contains("line_type")), "{issues:?}");
    // One the project alone has by that number is not known here.
    assert!(styled(&format!("line_type 9\n{line}")).1.iter().any(|issue| issue.contains("line_type")));
}

#[test]
fn an_area_has_the_pattern_the_inputs_give_it_over_its_ground() {
    let ring = "0,0,1, 2,0,1, 2,1,1, 0,1,1, 0,0,-1";
    let (object, issues) = styled(&format!(
        "fill hatch\npoly2_b 5, 7, ink, ground, {ring}\npoly2_b 5, 7, 4, 0, {ring}\npoly2_b{{2}} 5, 10, 4, -1, 0, 0, 0, {ring}\n\
         fill 64\npoly2_b 5, 7, 4, 19, {ring}\nfill 65\npoly2_b 5, 2, 4, 19, {ring}\nfill hatch\npoly2_b 2, 6, 4, 19, 1,1,901, 1,360,4001"
    ));
    let marks = object["symbols"].as_array().unwrap();
    let kinds: Vec<_> = marks.iter().map(|mark| if mark["fill"].is_null() { "line" } else { "fill" }).collect();
    assert_eq!(kinds, ["fill", "line", "fill", "line", "fill", "fill", "line", "fill", "fill"], "{object}");
    let fill = |i: usize| ["pattern", "ground", "fixed"].map(|key| marks[i]["fill"][key].clone());
    assert_eq!((fill(0), &marks[0]["pen"]), ([json!("Input_hatch"), json!("Input_ground"), json!(true)], &json!("Input_ink")));
    assert_eq!((fill(2), &marks[2]["pen"]), ([json!("Input_hatch"), json!(0), json!(true)], &json!(4)));
    assert_eq!(fill(4), [json!("Input_hatch"), json!(-1), json!(null)], "it lies by the polygon");
    assert_eq!((fill(5), &marks[5]["mask"]), ([json!(null), json!(null), json!(null)], &json!(null)), "all pen");
    assert_eq!((fill(7), &marks[7]["mask"], &marks[7]["pen"]), ([json!(null), json!(null), json!(null)], &json!(true), &json!(19)));
    assert_eq!(marks[8]["fill"]["circles"], json!([{"centre":["1000","1000"],"radius":"1000"}]));
    assert_eq!(marks[8]["fill"]["rings"], json!([]));
    assert!(marks.iter().all(|mark| mark["fill"]["outlined"].is_null()), "{object}");
    assert!(!issues.iter().any(|issue| issue.contains("fill")), "{issues:?}");
    assert_eq!((named(&object, "fillpattern"), &object["fill_patterns"]), (vec![("Input_hatch".into(), String::new())], &json!(null)));
    // What the part's own number says of the fill where it is all that is known.
    let (object, _) = styled(&format!("fill solid\npoly2_b 5, 7, ink, ground, {ring}"));
    assert_eq!(named(&object, "fillpattern"), [("Input_solid".into(), "Solid fill".into())]);
    assert_eq!(object["fill_patterns"], json!({"Solid fill":{"target":"drafting"}}));
    let (object, _) = styled(&format!("fill hatch\npoly2_b 5, 2, ink, ground, {ring}"));
    assert_eq!(named(&object, "fillpattern"), [("Input_hatch".into(), "Solid fill".into())], "nothing else shows where it is");
}

#[test]
fn a_mark_has_the_pen_the_script_draws_it_with() {
    let part = Part {
        signature: "GSYM".into(),
        placeable: true,
        sizes_mm: [("A", 900.), ("B", 600.), ("ZZYZX", 100.)].map(|(name, mm)| (name.to_owned(), mm)).into(),
        ..Part::default()
    };
    let entry = Entry { path: "Part.gsm".into(), part: Some(part), ..Entry::default() };
    let drawn = |script: &str| {
        let mut own = source::Scripts::default();
        own.by_role.insert("2DSC".into(), script.into());
        for (name, pen) in [("edge", "7"), ("ground", "19"), ("nothing", "0"), ("spare", "4")] {
            own.constant(name.into(), pen.into()).unwrap();
            own.pens.insert(name.into());
        }
        own.scalar("thick", "yesno", 1.).unwrap();
        for n in 0..61 {
            own.scalar(&format!("n{n}"), "number", f64::from(n)).unwrap();
        }
        crate::convert::translated(&Catalog::default(), &entry, Some((own, None))).0.definition.unwrap()
    };
    let pens = |object: &Value| -> Vec<Value> {
        let locals = object["locals"].as_array().cloned().unwrap_or_default();
        let whole = |pen: &Value| locals.iter().find(|own| own["name"] == *pen).map_or_else(|| pen.clone(), |own| own["formula"].clone());
        object["symbols"].as_array().unwrap().iter().map(|mark| whole(&mark["pen"])).collect()
    };
    let line = "line2 0, 0, a, 0";
    // One of the script's own, that of an input, a choice, and the pen of the placement before any and once it asks for it.
    let object = drawn(&format!(
        "{line}\npen 3\n{line}\npen edge\n{line}\nif thick then pen 5\n{line}\npen symb_view_pen\n{line}\nother = symb_view_pen\n\
         if thick then other = edge\npen other\n{line}"
    ));
    let chosen = ["if(Input_thick,5,Input_edge)", "if(Input_thick,Input_edge,-1)"].map(|pen| json!(pen));
    assert_eq!(pens(&object), [json!(null), json!(3), json!("Input_edge"), chosen[0].clone(), json!(null), chosen[1].clone()], "{object}");
    let input = |name: &str| object["parameters"].as_array().unwrap().iter().find(|own| own["name"] == name).cloned();
    assert_eq!(input("Input_edge").map(|own| (own["kind"].clone(), own["value"].clone())), Some((json!("integer"), json!(7))));
    assert_eq!(input("Input_spare"), None, "one nothing is drawn with is no input");
    // The ground of a fill has its own, and with none lets through what is under it.
    let ring = "0,0,1, a,0,1, a,b,1, 0,b,1, 0,0,-1";
    let object = drawn(&format!("fill 65\npen 2\npoly2_b 5, 3, edge, ground, {ring}\npoly2_b 5, 3, edge, 21, {ring}"));
    assert_eq!(pens(&object), [json!("Input_ground"), json!(2), json!(21), json!(2)], "{object}");
    assert_eq!(object["symbols"][0]["visible"], "not((Input_ground)=(0))");
    assert!(object["symbols"][1]["visible"].is_null() && object["symbols"][2]["visible"].is_null(), "{object}");
    let object = drawn(&format!("fill 65\npoly2_b 5, 3, edge, nothing, {ring}\nfill 12\npoly2_b 5, 2, edge, ground, {ring}"));
    assert_eq!(pens(&object), [json!("Input_nothing"), json!(null), json!("Input_edge")], "{object}");
    assert_eq!(object["symbols"][0]["visible"], "not((Input_nothing)=(0))", "none until it is given one");
    // An object holds so many inputs. Those of its shape come first, then the pens that draw the most.
    let many: String = (0..61).map(|n| format!("line2 0, n{n}, a, 0\n")).collect();
    let last = |object: &Value| pens(object).into_iter().skip_while(Value::is_null).collect::<Vec<_>>();
    let object =
        drawn(&format!("{many}pen spare\n{line}\npen ground\n{line}\npen nothing\n{line}\npen edge\n{line}\n{line}\nline2 1, 1, 2, 2"));
    let inputs = object["parameters"].as_array().unwrap();
    assert_eq!(
        (inputs.len(), inputs.iter().filter(|own| own["name"].as_str().unwrap().starts_with("Input_n")).count()),
        (64, 61),
        "{object}"
    );
    // Lines in one pen are joined, those in another are not.
    assert_eq!(last(&object), [json!("Input_spare"), json!(19), json!(null), json!("Input_edge"), json!("Input_edge")], "{object}");
}

#[test]
fn a_plan_with_too_many_marks_keeps_its_lines_before_its_blank_fills() {
    let mut b = Builder::new();
    for i in 0..700 {
        b.push("symbols", json!({"fill":{"rings":[]},"mask":true})).unwrap();
        b.push("symbols", json!({"line":[[i, 0], [i, 1]]})).unwrap();
    }
    let mut issues = Vec::new();
    assert!(!search::crowded(&b));
    assert_eq!(b.keep_plan_prefix(&mut issues), 0);
    assert_eq!((b.data["symbols"].as_array().map(Vec::len), issues.len()), (Some(700), 1));
}

/// A door or a window of our own, 900 by 2100, translated as a library part. `place` is what a project says of its wall.
fn hosted(signature: &str, scripts: [&str; 2], place: Value) -> Value {
    let opening = (!place.is_null()).then(|| serde_json::from_value(place).unwrap());
    let sizes_mm = [("A", 900.), ("B", 2100.)].map(|(name, mm)| (name.to_owned(), mm)).into();
    let part = Part { signature: signature.into(), placeable: true, sizes_mm, opening, ..Part::default() };
    let entry = Entry { path: "Part.gsm".into(), part: Some(part), ..Entry::default() };
    let mut own = source::Scripts::default();
    for (role, script) in ["3DSC", "2DSC"].into_iter().zip(scripts) {
        own.by_role.insert(role.into(), script.into());
    }
    own.scalar("gs_frame_thk", "length", 70.).unwrap();
    let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
    result.definition.unwrap_or_else(|| panic!("{:?}: {scripts:?}", result.issues))
}

#[test]
fn what_the_parameter_script_works_out_follows_the_others() {
    let run = |top: f64, vl: &str| {
        let sizes_mm = [("A", 900.), ("B", 2100.)].map(|(name, mm)| (name.to_owned(), mm)).into();
        let part = Part { signature: "GSYM".into(), placeable: true, sizes_mm, ..Part::default() };
        let entry = Entry { path: "Part.gsm".into(), part: Some(part), ..Entry::default() };
        let mut own = source::Scripts::default();
        own.by_role.insert("3DSC".into(), "block a, top, 1".into());
        own.by_role.insert("VLSC".into(), vl.into());
        own.scalar("top", "length", top).unwrap();
        let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
        let object = result.definition.unwrap_or_else(|| panic!("{:?}: {vl}", result.issues));
        let names = object["parameters"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        (names, object["forms"][0]["profile"][2][1].as_str().unwrap().to_owned())
    };
    let tied = "values 'a' range [0.1,]\nif GLOB_MODPAR_NAME = 'top' then\nparameters b = top + 0.1\nelse\ntop = b - 0.1\n\
                parameters top = top\nendif\nlock 'top'";
    let (names, top) = run(2000., tied);
    assert_eq!(names, ["Width", "Depth"]);
    assert!(top.contains("Depth") && top.contains("0.1"), "{top}");
    // One value or another, whatever the inputs.
    let (names, top) = run(1000., "if a < 2 then parameters top = 1 else parameters top = 3");
    assert_eq!(names, ["Width"]);
    assert!(top.contains("<(2)") && top.contains("if(") && top.contains('3'), "{top}");
    // One the part has another value of was set otherwise, and one kept in bounds is still typed in.
    for (value, vl) in [(1900., tied), (1000., "if top < 0.5 then parameters top = 0.5"), (1000., "parameters top = 'text'")] {
        let (names, top) = run(value, vl);
        assert_eq!(names, ["Width", "Input_top"], "{vl}");
        assert!(top.contains("Input_top"), "{top}");
    }
}

#[test]
fn a_door_stands_in_its_wall() {
    let scripts = ["addx -a / 2\nblock a, b, gs_frame_thk", "rect2 -a / 2, 0, a / 2, -gs_frame_thk"];
    let door = hosted("DSYM", scripts, Value::Null);
    assert_eq!(door["category"], "door");
    // Its height goes up and its depth into the wall, which lies towards smaller y.
    let form = &door["forms"][0];
    assert_eq!(form["plane"], "xz", "{form}");
    assert!(form["profile"][2][1].as_str().unwrap().contains("Height"), "{form}");
    let [from, to] = ["from", "to"].map(|key| form[key].as_str().unwrap());
    assert!(from.starts_with("(Face)+(min(0,") && from.contains("Input_gs_frame_thk") && to.starts_with("(Face)+(max(0,"), "{form}");
    assert!(door["symbols"].to_string().contains("Face"), "{door}");
    let local = |def: &Value, name: &str| {
        let own = def["locals"].as_array().unwrap().iter().find(|l| l["name"] == name).unwrap();
        own["formula"].as_str().unwrap().to_owned()
    };
    assert_eq!([local(&door, "Wall_Thickness"), local(&door, "Face")], ["Wall Thickness", "Wall Thickness / 2 - Reveal"]);
    let names =
        |def: &Value| def["parameters"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect::<BTreeSet<_>>();
    assert_eq!(names(&door), ["Height", "Input_gs_frame_thk", "Reveal", "Width"].map(String::from).into());
    // One set back from the other side has its frame's far face there.
    let turned = hosted("DSYM", scripts, json!({"kind":"window","reveal_side":true,"reveal_mm":40,"wall_thickness_mm":300}));
    assert_eq!(turned["category"], "window");
    let face = local(&turned, "Face");
    assert!(face.starts_with("Reveal + (") && face.contains("Input_gs_frame_thk") && face.ends_with("- Wall Thickness / 2"), "{face}");
    let reveal = turned["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Reveal").unwrap();
    assert_eq!(reveal["value"], 40.);
}

#[test]
fn a_door_reads_its_wall() {
    // A lining as deep as the wall is, however thick that comes to be.
    let door = hosted("DSYM", ["addz -wido_sill\nblock 0.02, b, wall_thickness", ""], Value::Null);
    let form = door["forms"][0].to_string();
    assert!(form.contains("Wall_Thickness") && form.contains("Reveal"), "{form}");
    // One that counts by it keeps the wall and the depth it has.
    let door =
        hosted("DSYM", ["for i = 1 to wall_thickness * 10\nblock 0.02, b, 0.05\naddx 0.1\nnext i", ""], json!({"wall_thickness_mm":300}));
    assert_eq!(door["forms"].as_array().unwrap().len(), 3);
    assert_eq!(door["locals"], json!([{"name":"Face","formula":"Wall Thickness / 2 - Reveal"}]));
    let door = hosted("DSYM", ["for i = 1 to wido_sill * 10\nblock 0.02, b, 0.05\naddx 0.1\nnext i", ""], json!({"reveal_mm":200}));
    assert!(door["parameters"].as_array().unwrap().contains(&json!({"name":"Reveal","kind":"length","formula":"200"})), "{door}");
}

#[test]
fn the_view_options_nobody_has_chosen_hide_nothing_of_a_part() {
    let detail = "if glob_preview_mode = 1 | glob_preview_mode = 3 then\ndetail = 2\nelse\ndetail = 0\n\
                  found = libraryglobal('view', 'detail', detail)\nendif\nif detail = 0 then end\nblock a, b, detail";
    let forms = |script: &str| hosted("DSYM", [script, "line2 0, 0, a, 0"], Value::Null)["forms"].as_array().unwrap().clone();
    let door = forms(detail);
    assert_eq!(door.len(), 1, "{door:?}");
    // What only the dialog shows is no part of the door.
    let sample = "block a, b, 0.05\nif glob_preview_mode = 1 then\nblock a, b, 1\nelse\nfound = 0\nendif";
    assert_eq!(forms(sample).len(), 1);
}

#[test]
fn a_door_cuts_its_wall() {
    // Nothing but a hole is an opening all the same.
    let empty = hosted("DSYM", ["", ""], Value::Null);
    let holes = |def: &Value| def["forms"].as_array().unwrap().iter().filter(|f| f["cuts"] == "host").cloned().collect::<Vec<_>>();
    assert_eq!((holes(&empty).len(), empty["forms"].as_array().unwrap().len()), (1, 1));
    // A door with a body of its own has the hole every door has, unsaid.
    assert!(holes(&hosted("DSYM", ["block a, b, 0.05", ""], Value::Null)).is_empty());
    // Its own holes stand for that one. A wider one goes through the wall and a niche as far as it says.
    let own = "wallhole 4, 1, -a, 0, 15, a, 0, 15, a, b, 15, -a, b, 15\nwallniche 4, 1, 2, 0, 0, 1, 0.12, -a, 0, 15, a, 0, 15, a, b, 15, -a, b, 15\nblock a, b, 0.05";
    let door = hosted("DSYM", [own, ""], Value::Null);
    let cuts = holes(&door);
    assert_eq!(cuts.len(), 2, "{cuts:?}");
    assert!(cuts.iter().all(|cut| cut["void"] == true && cut["plane"] == "xz" && cut.get("reach").is_none()), "{cuts:?}");
    assert_eq!([&cuts[0]["from"], &cuts[0]["to"]], ["-Wall Thickness / 2 - 2", "Wall Thickness / 2 + 2"]);
    assert!(cuts[1]["from"].as_str().unwrap().contains("Face") && cuts[1]["to"] == "Face", "{}", cuts[1]);
    // One without an end goes past the wall, and has a length where it starts beyond a thin one.
    let endless = "wallniche 4, 1, 18, 0, 0, 1, 0.12, -a, 0, 15, a, 0, 15, a, b, 15, -a, b, 15\nblock a, b, 0.05";
    let cuts = holes(&hosted("DSYM", [endless, ""], Value::Null));
    let ends = ["from", "to"].map(|key| cuts[0][key].as_str().unwrap());
    assert!(ends.iter().any(|end| end.starts_with("max(Wall Thickness / 2 + 2, (") && end.ends_with(") + 1)")), "{ends:?}");
    // One of its own for some inputs only leaves the usual one for the others.
    let some = "if a > 1 then wallhole 4, 1, -a, 0, 15, a, 0, 15, a, b, 15, -a, b, 15\nblock a, b, 0.05";
    let cuts = holes(&hosted("DSYM", [some, ""], Value::Null));
    assert_eq!(cuts.len(), 2);
    let test = cuts[1]["visible"].as_str().unwrap();
    assert_eq!(cuts[0]["visible"], format!("not(or({test},0))"));
}

#[test]
fn a_tube_that_runs_back_along_itself_ends_there_and_starts_anew() {
    let square = "0, 0, 0, 0.1, 0, 0, 0.1, 0.1, 0, 0, 0.1, 0, 0, 0, 0";
    let back = model(&format!("tube 5, 5, 51, {square}, -1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0.5, 0, 0, 0, 0.4, 0, 0, 0"));
    assert_eq!(back.len(), 2);
    assert!(back.iter().all(|form| form.get("allow_surface").is_none()), "{back:?}");
}

#[test]
fn flat_faces_and_their_edges_are_read_as_loosely_as_they_are_written() {
    // A disc, and a hole that says where it starts.
    let disc = model("circle a");
    assert_eq!((disc[0]["allow_surface"].clone(), disc[0]["sketch"].as_array().map(Vec::len)), (json!(true), Some(1)));
    let tray = |start: &str| {
        let hole = format!("0.3,0.1,{start}, 1.7,0.1,0, 1.7,0.9,0, 0.3,0.9,0, 0.3,0.1,-1");
        model(&format!("poly_ 10, 0,0,0, 2,0,0, 2,1,0, 0,1,0, 0,0,-1, {hole}"))[0]["sketch"].clone()
    };
    assert!(tray("0").is_array());
    assert_eq!(tray("600"), tray("0"));
    // Flags that mean nothing change nothing.
    let plain = |flag: &str| model(&format!("prism_ 4, 1, 0,0,15, 1,0,{flag}, 1,1,15, 0,1,15"))[0]["profile"].clone();
    assert_eq!(plain("15"), plain("31"));
}

/// Whether every side of a body's faces meets another one the other way round.
fn is_solid(form: &Value) -> bool {
    form.get("polyhedron").is_some() && form.get("allow_surface").is_none()
}

#[test]
fn an_upright_section_keeps_its_width_round_the_corners_of_its_path() {
    let square = "0, 0, 0, 0.1, 0, 0, 0.1, 0.2, 0, 0, 0.2, 0, 0, 0, 0";
    // Along X, then along Y. The first and the last point only say which way the ends look.
    let path = "-1, 0, 0, 0, 0, 0, 1, 0, 0.5, 1, 1, 0.5, 1, 2, 0.5";
    let tube = model(&format!("tubea 5, 5, 3, {square}, {path}"));
    assert!(is_solid(&tube[0]), "{tube:?}");
    let points: Vec<P3> = serde_json::from_value(tube[0]["polyhedron"]["points"].clone()).unwrap();
    let has = |p: P3| points.iter().any(|q| p.iter().zip(q).all(|(a, b)| (a - b).abs() < 1e-6));
    let side = 100. * 0.5_f64.sqrt();
    assert!(has([0., 0., 0.]) && has([0., 100., 200.]), "{points:?}");
    assert!(has([1000., 0., 500.]) && has([1000. - side, side, 700.]) && has([900., 1000., 500.]), "{points:?}");
    // One that comes back to its start needs no ends.
    let ring = "0, 1, 0, 0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0";
    assert!(is_solid(&model(&format!("tubea 5, 7, 0, {square}, {ring}"))[0]));
}

#[test]
fn a_net_of_heights_is_a_body_with_a_base_and_sides() {
    let heights = "0.1, 0.2, 0.1, 0.1, 0.3, 0.1";
    let net = model(&format!("mesh a, 1, 3, 2, 5, {heights}"));
    assert!(is_solid(&net[0]), "{net:?}");
    assert_eq!(net[0]["polyhedron"]["points"].as_array().unwrap().len(), 12);
    assert_eq!(model(&format!("mesh 1, 1, 3, 2, 0, {heights}"))[0]["allow_surface"], true);
}

/// The bodies of a script that calls the macro `Rows`, and that macro's.
fn with_macro(script: &str, rows: &str) -> Vec<Value> {
    let part = |script: &str| {
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("3DSC".into(), script.into());
        scripts
    };
    let entry = |path: &str| Entry { path: path.into(), part: Some(Part::default()), ..Entry::default() };
    let catalog = Catalog { entries: vec![entry("Rows.gsm")], ..Catalog::default() };
    let loaded = Loaded::default();
    let mut called = part(rows);
    called.scalar("count", "integer", 1.).unwrap();
    called.scalar("share", "number", 1.).unwrap();
    loaded.macros.borrow_mut().insert(("rows".into(), String::new(), String::new()), (0, std::rc::Rc::new(called)));
    let mut issues = Vec::new();
    let mut context = Context::new(&catalog, &loaded, &mut issues);
    let mut b = Builder::new();
    b.input("Width", "length", json!(1000)).unwrap();
    b.input("Rows", "integer", json!(3)).unwrap();
    b.vars.insert("a".into(), "(Width / 1000)".into());
    b.vars.insert("rows".into(), "Rows".into());
    context.run(&mut b, &entry("Part.gsm"), &part(script), "3DSC", Frame::default()).unwrap();
    b.data["forms"].as_array().unwrap().clone()
}

#[test]
fn a_macro_and_its_caller_share_the_values_put_aside() {
    let caller = "put 0.2\ncall 'Rows'\nblock 1, 1, get(1)\nblock nsp, 1, get(1)";
    let forms = with_macro(caller, "block 1, 1, get(1)\nput 0.3, 0.4");
    let tops: Vec<_> = forms.iter().map(|form| form["to"].as_str().unwrap().parse::<f64>().unwrap()).collect();
    assert_eq!(tops, [200., 300., 400.]);
    assert_eq!(forms[2]["profile"][1][0], "1000");
}

#[test]
fn a_count_of_a_macro_takes_the_nearest_whole_number() {
    let wide = |given: &str| {
        let forms = with_macro(&format!("call 'Rows' parameters {given}"), "block count, share, 1");
        [forms[0]["profile"][1][0].clone(), forms[0]["profile"][2][1].clone()].map(|x| x.as_str().unwrap_or_default().to_owned())
    };
    assert_eq!(wide("count = 29 / 4, share = 29 / 4"), ["7000", "7250"]);
    assert_eq!(wide("count = 6.96")[0], "7000");
    // One the inputs make is rounded as they change, unless it's whole in any case.
    assert!(wide("count = a / 0.3")[0].contains("round("), "{:?}", wide("count = a / 0.3"));
    for whole in ["rows", "rows * 2 + 1", "int(a / 0.3)", "max(2, rows)", "(a > 2)"] {
        assert!(!wide(&format!("count = {whole}"))[0].contains("round("), "{whole}: {:?}", wide(&format!("count = {whole}")));
    }
}

#[test]
fn a_line_of_else_may_end_its_condition() {
    let forms = model("if a > 2 then\nx = 1\nelse x = 2\nif flag then\nblock x, 1, 1\nendif\nblock 1, 1, 1");
    assert_eq!(forms.len(), 2);
    assert!(forms[0]["profile"][1][0].as_str().unwrap().contains("Width"));
    // With its end said it is an ordinary one.
    let forms = model("x = 0\nif x > 2 then\nx = 1\nelse x = 2\nendif\nblock x, 1, 1");
    assert_eq!(forms[0]["profile"][1][0], "2000");
}

#[test]
fn a_text_has_about_the_width_of_its_letters() {
    let style = "define style 'note' 'Arial', 5, 1, 0\n";
    let wide = |text: &str| size(&format!("{style}style 'note'"), &format!("stw({text}) / 1000")) / 5.;
    assert!((0.7..0.85).contains(&wide("'0'")), "{}", wide("'0'"));
    assert!(wide("'WW'") > 2. * wide("'il'"));
    assert_eq!(size("", "stw('') / 1000 + 1"), 1000.);
}

#[test]
fn a_shape_that_narrows_to_a_point_may_have_no_end() {
    let forms = model("cutform 2, 2, 25, 0, 0, 0.5, 0.2, 0, 0, 900, 0.1, 360, 4000\nblock 1, 1, 1\ncutend");
    let cut = forms.iter().find(|form| form["void"] == true).unwrap();
    let ends = ["from", "to"].map(|key| cut[key].as_str().unwrap().parse::<f64>().unwrap());
    assert!(ends[0] < -999. && (499.0..500.).contains(&ends[1]), "{cut}");
    assert_eq!(cut["sketch"].as_array().unwrap().len(), 2);
}

#[test]
fn a_turn_about_any_axis_is_one() {
    let forms = model("rot 1, 1, 0, 30\nblock 1, 1, 1");
    let turn = &forms[0]["transforms"][0]["turn"];
    assert!(turn["degrees"] == "30" && (turn["axis"][0].as_f64().unwrap() - 0.5_f64.sqrt()).abs() < 1e-12, "{turn}");
}

#[test]
fn a_bent_prism_may_have_steps_holes_and_curves() {
    let form = |rows: &str, n: usize| model(&format!("bprism_ 1, 1, 1, {n}, 0.02, 1, {rows}")).remove(0);
    let volume = |form: &Value| {
        let mesh: Vec<[P3; 3]> = serde_json::from_value(form["mesh"].clone()).unwrap();
        mesh.iter()
            .map(|[a, b, c]| (0..3).map(|i| a[i] * (b[(i + 1) % 3] * c[(i + 2) % 3] - b[(i + 2) % 3] * c[(i + 1) % 3])).sum::<f64>())
            .sum::<f64>()
            / 6e9
    };
    // A step, then two spans one over the other.
    let step = form("0, 0, 15, 0.5, 0, 15, 0.5, 0.2, 15, 0.2, 0.2, 15, 0.2, 0.6, 15, 0, 0.6, 15, 0, 0, -1", 7);
    assert!((volume(&step) / (0.18 * 0.02) - 1.).abs() < 0.03, "{}", volume(&step));
    let cup = form("0, 0, 15, 0.5, 0, 15, 0.5, 0.2, 15, 0.2, 0.2, 15, 0.2, 0.4, 15, 0.5, 0.4, 15, 0.5, 0.6, 15, 0, 0.6, 15, 0, 0, -1", 9);
    assert!((volume(&cup) / (0.24 * 0.02) - 1.).abs() < 0.03, "{}", volume(&cup));
    let hole = form("0, 0, 15, 0.5, 0, 15, 0.5, 0.6, 15, 0, 0.6, 15, 0, 0, -1, 0.1, 0.1, 15, 0.1, 0.2, 15, 0.2, 0.2, 15, 0.1, 0.1, -1", 9);
    assert!((volume(&hole) / (0.295 * 0.02) - 1.).abs() < 0.03, "{}", volume(&hole));
    let round = form("0, 0.1, 15, 0, 0, 900, 0.1, 360, 4015", 3);
    assert!((volume(&round) / (std::f64::consts::PI * 0.01 * 0.02) - 1.).abs() < 0.05, "{}", volume(&round));
}

#[test]
fn a_mass_rises_to_its_ridges() {
    let rows = "0, 0, 0, 15, 2, 0, 0, 15, 2, 1, 0, 15, 0, 1, 0, 15, 0, 0, 0, -1";
    let mass = model(&format!("mass 1, 1, 1, 5, 2, 5, 0.1, {rows}, 0.5, 0.5, 0.5, 0, 1.5, 0.5, 0.5, -1"));
    assert!(is_solid(&mass[0]), "{mass:?}");
    let points: Vec<P3> = serde_json::from_value(mass[0]["polyhedron"]["points"].clone()).unwrap();
    assert!(points.len() == 10 && points.contains(&[500., 500., 500.]) && points.contains(&[2000., 1000., -100.]));
    let slab = model("cslab_ 1, 1, 1, 4, 0.2, 0, 0, 0, 15, 2, 0, 0, 15, 2, 1, 1, 15, 0, 1, 1, 15");
    assert!(is_solid(&slab[0]) && slab[0]["polyhedron"]["points"].as_array().unwrap().len() == 8);
    let tube = model(
        "tube{2} 1, 1, 1, 5, 4, 3, 0, 0, 0, 1, 0.1, 0, 0, 1, 0.1, 0.1, 0, 1, 0, 0.1, 0, 1, 0, 0, -1, 1, -1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0",
    );
    assert!(is_solid(&tube[0]), "{tube:?}");
}

#[test]
fn curves_go_through_their_points_the_way_they_are_told() {
    let line = |script: &str| -> Vec<[f64; 2]> {
        let marks = plan(script);
        let points: Vec<[Value; 2]> = serde_json::from_value(marks[0]["line"].clone()).unwrap();
        points.iter().map(|p| p.each_ref().map(|x| x.as_f64().unwrap_or_else(|| x.as_str().unwrap().parse().unwrap()))).collect()
    };
    let wave = line("spline2a 2, 0, 0, 0, 90, 0, 0.5, 1, 0, -90, 0.5, 0");
    assert_eq!((wave.len(), wave[0]), (9, [0., 0.]));
    assert!((wave[4][0] - 500.).abs() < 1e-6 && (wave[4][1] - 375.).abs() < 1e-6, "{wave:?}");
    let ring = line("spline2 3, 1, 0, 0, 0, 1, 0, 120, 0.5, 0.8, 240");
    assert!(ring.len() == 25 && ring[0] == ring[24]);
}

#[test]
fn a_text_unset_in_one_arm_is_an_empty_one_there() {
    let forms = model("if flag then note = ''\nboth = note + ''\nif both = '' then block 1, 1, 1");
    assert_eq!(forms.len(), 1);
}

#[test]
fn jumps_past_one_another_leave_each_arm_its_own_lines() {
    let script = "for t = 1 to 2\nif a > t then goto 20\nblock 1, 1, 1\ngoto 30\n20: block 2, 1, 1\n30: next t\nblock 3, 1, 1";
    let forms = model(script);
    assert_eq!(forms.len(), 5);
    assert_eq!(forms.iter().filter(|form| form.get("visible").is_none()).count(), 1);
    let forms =
        model("where = 'SPOT_' + str('%.0m', 2)\ngosub where\nend\n'SPOT_1':\nblock 1, 1, 1\nreturn\n'SPOT_2':\nblock 2, 1, 1\nreturn");
    assert_eq!((forms.len(), &forms[0]["profile"][1][0]), (1, &json!("2000")));
}

#[test]
fn a_tube_told_nothing_about_its_ends_has_square_ones() {
    let ends = |rows: &str| -> Vec<P3> {
        let forms = model(&format!("tube 4, 4, 63, 0, 0, 0, 0.1, 0, 0, 0.1, 0.1, 0, 0, 0.1, 0, {rows}"));
        serde_json::from_value(forms[0]["polyhedron"]["points"].clone()).unwrap()
    };
    let told = ends("-1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0");
    assert_eq!(told, ends("0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0"));
    assert!(model("tube 4, 4, 63, 0, 0, 0, 0.1, 0, 0, 0.1, 0.1, 0, 0, 0.1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0").is_empty());
}

#[test]
fn an_outline_without_points_draws_nothing() {
    let marks = plan(
        "if kind = 1 then put 0, 0, 1, 1, 0, 1, 1, 1, 1\nif kind = 2 then put 0, 0, 1, 1, 0, 1, 1, 1, 1, 0, 1, 1\npoly2_b nsp / 3, 1, 1, 1, get(nsp)",
    );
    assert!(marks.is_empty(), "{marks:?}");
}

#[test]
fn a_list_among_values_stands_for_all_of_its_cells() {
    let script = "dim rows[3][2], more[]\nrows[1][1] = 0.5\nrows[2][2] = 1\nrows[3][1] = 0.5\nmore[1] = 0\nmore[2] = 1\nput rows, more\nprism 4, 1, get(nsp)";
    assert_eq!(model(script)[0]["profile"], json!([["500", "0"], ["0", "1000"], ["500", "0"], ["0", "1000"]]));
}

#[test]
fn prisms_lean_at_the_top_or_at_their_sides() {
    let corners = |script: &str| -> Vec<P3> {
        let forms = model(script);
        assert!(forms.len() == 1 && is_solid(&forms[0]), "{script}: {forms:?}");
        serde_json::from_value(forms[0]["polyhedron"]["points"].clone()).unwrap()
    };
    // The top rises to the left of the X axis by one in one.
    let top = corners("sprism_ 1, 1, 1, 3, 0, 0, 1, 0, 0.5, 45, 0, 0, 15, 2, 0, 15, 0, 1, 15");
    assert!(top.contains(&[0., 1000., 1500.]) && top.contains(&[2000., 0., 500.]) && top.contains(&[0., 1000., 0.]), "{top:?}");
    let roof = corners("croof_ 1, 1, 1, 4, 0, 0, 1, 0, 0, 45, sqr(2), 0, 0, 0, 15, 2, 0, 0, 15, 2, 1, 0, 15, 0, 1, 0, 15");
    let near = |list: &[P3], p: P3| list.iter().any(|q| (0..3).all(|i| (p[i] - q[i]).abs() < 1e-6));
    assert!(near(&roof, [2000., 1000., 1000.]) && near(&roof, [2000., 0., 2000.]), "{roof:?}");
    let hip = corners("cprism_{2} 1, 1, 1, 5, 1, 0, 0, -45, 15, 1, 4, 0, 0, 15, 1, 4, 4, 0, 15, 1, 0, 4, 0, 15, 1, 0, 0, -45, -1, 1");
    assert!(near(&hip, [0., 1000., 0.]) && near(&hip, [0., 0., 1000.]) && near(&hip, [4000., 4000., 0.]), "{hip:?}");
    let wall = model("cwall_ 1, 1, 1, 3, 0, 5, 5, 0, 0.2, 15, 15, 15, 15, 1, 1, 1, 2, 2, 1, 0");
    assert_eq!(wall.len(), 1);
}

#[test]
fn small_liberties_of_a_script_are_understood() {
    assert_eq!(size("size = 0\nif 2 < 180then size = 3", "size"), 3000.);
    assert_eq!(size("dim list[3][2]\nlist[2][1] = 4\nk = 1", "list[k + 1.0][1]"), 4000.);
    assert_eq!(size("dict shape\nshape.at[1] = 2", "shape.at[0] + 1"), 1000.);
    assert_eq!(plan("text2 0, 0, str (y~, 6, 3)").len(), plan("text2 0, 0, '0'").len());
    let moved = model("rotz(90)\nblock 1, 2, 3");
    assert_eq!(moved.len(), 1);
}

#[test]
fn a_contour_that_starts_with_an_arc_sets_off_from_the_one_before() {
    let marks = plan("poly2_ 6, 7, 0,0,1, 4,0,1, 4,4,1, 0,4,-1, 0,5,900, 0,90,4001");
    assert!(!marks.is_empty());
    let forms = model("add 1, 0, 0\nprism_ 6, 1, 0,0,15, 4,0,15, 4,4,15, 0,4,-1, 1,1,915, 1,360,4015");
    assert_eq!(forms.len(), 1);
}

/// The inputs of a part with the lengths `depth` and `gap`, the whole number `style` and the angle `turn`, by its parameter script.
fn inputs(script: &str) -> BTreeMap<String, Value> {
    let part = Part { signature: "GSYM".into(), placeable: true, ..Part::default() };
    let entry = Entry { path: "Part.gsm".into(), part: Some(part), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    for (name, kind, value) in [("depth", "length", 200.), ("gap", "length", 20.), ("style", "integer", 2.), ("turn", "angle", 30.)] {
        scripts.scalar(name, kind, value).unwrap();
    }
    let title = |text: &str, heading: &str, hidden| source::Title { text: text.into(), heading: heading.into(), hidden };
    scripts.titles.insert("depth".into(), title("Board depth", "Board", false));
    scripts.titles.insert("gap".into(), title("Gap", "Board", true));
    scripts.by_role.insert("3DSC".into(), "rotz turn\nblock depth, gap, style".into());
    scripts.by_role.insert("VLSC".into(), script.into());
    let made = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0;
    let list = made.definition.unwrap()["parameters"].as_array().unwrap().clone();
    list.into_iter().map(|input| (input["name"].as_str().unwrap().trim_start_matches("Input_").to_owned(), input)).collect()
}

#[test]
fn inputs_have_the_titles_and_the_values_of_the_source() {
    let script = "dim sizes[], words[]
        sizes[1] = 0.1 : sizes[2] = 0.2 : words[1] = 'thin' : words[2] = 'thick'
        values{2} 'depth' sizes, words
        values 'gap' range (0, 0.5 - 0.1]
        if depth > 0.1 then
            values{2} 'style' 1, 'plain', 2, 'round'
        else
            values 'style' 1, 3
        endif
        values 'turn' 0, 30, 60, custom";
    let all = inputs(script);
    let depth = &all["depth"];
    assert_eq!(
        (&depth["input"]["id"], &depth["input"]["labels"], &depth["group"]),
        (&json!("depth"), &json!({"und":"Board depth"}), &json!("Board"))
    );
    assert_eq!(depth["input"]["choices"], json!([100.0, 200.0]));
    assert_eq!(depth["input"]["choice_labels"], json!({"und":["thin","thick"]}));
    let gap = &all["gap"];
    assert_eq!((&gap["input"]["min"], &gap["input"]["max"], &gap["group"]), (&json!(0.0), &json!(400.0), &Value::Null));
    // Whichever way the other input takes it.
    assert_eq!(all["style"]["input"]["choices"], json!([1, 2, 3]));
    assert_eq!(all["style"]["input"]["choice_labels"], json!({"und":["plain","round","3"]}));
    assert!(all["turn"].get("input").is_none(), "{:?}", all["turn"]);
}

#[test]
fn a_list_that_does_not_always_hold_limits_nothing() {
    for script in [
        "if depth > 0.1 then values 'gap' 0.02, 0.03",
        "values 'gap' 0.02, depth",
        "values 'gap' 0.05, 0.06",
        "values 'gap' range [0.05, 1]",
    ] {
        let gap = &inputs(script)["gap"]["input"];
        assert!(["choices", "min", "max"].iter().all(|key| gap.get(key).is_none()), "{script}: {gap}");
    }
    // The last one said holds, and the name may be in a variable.
    let gap = &inputs("own = 'gap'\nvalues own 0.05\nvalues own 0.02, 0.03")["gap"]["input"];
    assert_eq!(gap["choices"], json!([20.0, 30.0]));
}
