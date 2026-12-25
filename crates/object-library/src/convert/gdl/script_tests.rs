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
        assert_eq!((&void["cuts"], &void["from"]), (&json!("forms"), &json!("0")), "{shape}");
        void
    };
    // Half of the way to a point over the middle.
    let point = cut("2, 1 + 2, 0.5, 1, 2, 1");
    assert_eq!((&point["to"], &point["top"][0]["start"]), (&json!("1000"), &json!(["250", "500"])), "{point}");
    assert!(point["top"][0]["end"].to_string().contains("Width"));
    // To an edge along the Y axis: only X narrows.
    let edge = cut("3, 1 + 2, 0.5, 1, 2, 1");
    assert_eq!(edge["top"][0]["start"], json!(["250", "0"]), "{edge}");
    // All the way it ends just short of nothing.
    assert_eq!(cut("2, 1 + 2, 0.5, 1, 2, 0")["to"], "1999.8");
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
        scripts.surfaces.insert(name.into());
    }
    scripts.by_role.insert("3DSC".into(), script.into());
    let (mut b, mut issues) = (Builder::new(), Vec::new());
    b.shared.on = true;
    b.data["name"] = json!("Part");
    b.input("Flag", "yesno", json!(true)).unwrap();
    b.vars.insert("flag".into(), "Flag".into());
    b.vars.values.extend(scripts.constants.clone());
    b.surfaces(&scripts);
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
