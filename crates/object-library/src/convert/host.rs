//! Doors and windows in their wall. A script lays one on the wall's face: x along it, y up, z into it, its plan turned out of
//! it. The object stands upright in the middle of the wall, y out of it, so one quarter turn fits the body and none the plan.
use super::*;
use crate::{Opening, OpeningKind, Part};

/// The wall's thickness, by a name the scripts' formulas can hold.
pub(super) const WALL: &str = "Wall_Thickness";
/// How deep in the wall it sits.
pub(crate) const REVEAL: &str = "Reveal";
/// Where the plane it is drawn on lies, out of the middle of the wall.
pub(super) const FACE: &str = "Face";
/// What parts call the thickness of their frame.
pub(super) const FRAME: &str = "gs_frame_thk";
/// The wall of a part that stands in none.
const THICKNESS: f64 = 200.;

/// How thick the frame is where the project says other than the part's own parameter for it does.
pub(crate) fn frame_depth(opening: &Opening, scripts: &source::Scripts) -> Option<f64> {
    let own = scripts.fields.get(FRAME).map(|(_, mm)| *mm);
    opening.frame_depth_mm.filter(|mm| own.is_none_or(|own| (own - mm).abs() > 0.01))
}

/// What a part says of its place, unless a project does.
pub(super) fn told(part: &Part) -> [(&'static str, f64); 2] {
    let own = |value: fn(&Opening) -> Option<f64>, other: f64| part.opening.as_ref().and_then(value).unwrap_or(other);
    [(WALL, own(|o| o.wall_thickness_mm, THICKNESS)), (REVEAL, own(|o| o.reveal_mm, 0.))]
}

/// What a script reads of the wall by `name`, in metres.
pub(super) fn known(part: &Part, name: &str) -> Option<f64> {
    let known = told(part).into_iter().zip([gdl::WALL_THICKNESS, gdl::WALL_REVEAL]).find(|(_, reads)| reads.contains(&name))?;
    Some(known.0.1 / 1000.)
}

/// Give the scripts their wall as inputs, save those `held` at the values the project has.
pub(super) fn inputs(b: &mut Builder, part: &Part, held: &BTreeSet<String>) -> Result<()> {
    for ((name, mm), reads) in told(part).into_iter().zip([gdl::WALL_THICKNESS, gdl::WALL_REVEAL]) {
        let value = if held.contains(name) {
            (mm / 1000.).to_string()
        } else {
            b.input(name, "length", json!(mm))?;
            format!("({name} / 1000)")
        };
        for read in reads {
            b.vars.insert((*read).into(), value.clone());
        }
    }
    Ok(())
}

/// An opening whose master delegates both drawing and settings to a macro.
pub(super) fn delegates_sizes(scripts: &source::Scripts) -> bool {
    ["VLSC", "2DSC", "3DSC"].iter().all(|role| scripts.by_role.get(*role).is_none_or(|script| script.trim().is_empty()))
        && scripts.fields.iter().any(|(name, (kind, _))| name.starts_with("ac_") && *kind == "length")
        && scripts.by_role.get("1DSC").is_some_and(|master| words(master).any(|word| word.eq_ignore_ascii_case("call")))
}

/// Every input of an opening of its own, for one that keeps them all.
pub(super) fn whole() -> BTreeSet<String> {
    ["Width", "Height", REVEAL, WALL].map(String::from).into()
}

pub(super) fn face(part: &Part, depth: &str) -> String {
    let turned = part.opening.as_ref().is_some_and(|o| o.reveal_side == Some(true));
    if turned { format!("{REVEAL} + ({depth}) - Wall Thickness / 2") } else { format!("Wall Thickness / 2 - {REVEAL}") }
}

/// Turn what the scripts drew into a door or a window: its hole, its sizes and where it sits in the wall. `depth` is how
/// thick its frame is, in millimetres. An input `held` when the scripts ran can't be another one now.
pub(super) fn stand(def: &mut Value, part: &Part, depth: &str, held: &BTreeSet<String>, sources: [Option<String>; 2]) -> Result<()> {
    let window = match part.opening.as_ref().and_then(|o| o.kind.as_ref()) {
        Some(kind) => matches!(kind, OpeningKind::Window),
        None => part.signature == "WSYM",
    };
    def["category"] = json!(if window { "window" } else { "door" });
    let list = def["parameters"].as_array_mut().ok_or("missing parameters")?;
    // The wall says how thick it is, not whoever places a door in it.
    list.retain(|p| p["name"] != WALL);
    let [_, (_, reveal)] = told(part);
    let [width, height] = sources;
    let sizes = [("Width", part.sizes_mm.get("A"), width), ("Height", part.sizes_mm.get("B"), height), (REVEAL, Some(&reveal), None)];
    for (name, mm, source) in sizes {
        let mm = mm.filter(|mm| name == REVEAL || **mm > 0.).ok_or("an opening without a size")?;
        if held.contains(name) {
            list.push(json!({"name":name,"kind":"length","formula":mm.to_string()}));
        } else if let Some(input) = source
            .filter(|input| list.iter().any(|p| p["name"] == input.as_str() && p["kind"] == "length" && p["value"].as_f64() == Some(*mm)))
        {
            // The profile controls the opening itself. Use the same input for
            // the part, its nominal dimensions and the wall's clearance.
            list.retain(|p| p["name"] != name);
            list.push(json!({"name":name,"kind":"length","formula":input}));
        } else if !list.iter().any(|p| p["name"] == name) {
            list.push(json!({"name":name,"kind":"length","value":mm}));
        }
    }
    if list.len() > MAX_INPUTS {
        return Err("too many inputs for an opening".into());
    }
    let mut locals = vec![json!({"name":FACE,"formula":face(part, depth)})];
    if !held.contains(WALL) {
        locals.insert(0, json!({"name":WALL,"formula":"Wall Thickness"}));
    }
    if let Some(known) = def["locals"].as_array_mut() {
        locals.append(known);
    }
    if locals.len() > MAX_LOCALS {
        return Err("too many formulas for an opening".into());
    }
    def["locals"] = json!(locals);
    let forms = def["forms"].as_array_mut().ok_or("missing forms")?;
    // Holes of its own stand for the one every door and window has, where the inputs give it any.
    let own: Vec<_> = forms.iter().filter(|form| form["cuts"] == "host").map(|form| form["visible"].as_str()).collect();
    let tests: Option<Vec<_>> = own.iter().copied().collect();
    if forms.is_empty() || !own.is_empty() && tests.is_some() {
        if forms.len() >= MAX_FORMS {
            return Err("too many forms for an opening".into());
        }
        let hole = json!([["-Width / 2", "0"], ["Width / 2", "0"], ["Width / 2", "Height"], ["-Width / 2", "Height"]]);
        let [from, to] = through();
        let mut hole = json!({"plane":"xz","void":true,"cuts":"host","profile":hole,"from":from,"to":to});
        if let Some(tests) = tests.filter(|tests| !tests.is_empty()) {
            let tests: BTreeSet<_> = tests.into_iter().collect();
            hole["visible"] = json!(format!("not(or({}))", tests.into_iter().chain(["0"]).collect::<Vec<_>>().join(",")));
        }
        forms.insert(0, hole);
    }
    Ok(())
}

/// From one side of the wall to the other, and a little past both.
pub(super) fn through() -> [&'static str; 2] {
    ["-Wall Thickness / 2 - 2", "Wall Thickness / 2 + 2"]
}
