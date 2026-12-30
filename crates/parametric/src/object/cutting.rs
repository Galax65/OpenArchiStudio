//! What a void takes of the forms before it: all of them or those of some groups, and as far as
//! its own ends or without one. A void with no end is made just large enough for what it cuts.

use super::*;
use crate::geom;
use crate::geom::Region;

/// Which way a void goes on without an end along its plane's normal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    /// From its `from` on.
    Above,
    /// Up to its `to`.
    Below,
    /// Both ways.
    Through,
}

impl Reach {
    /// The same way, told from the plane's other side.
    pub(super) fn turned(self) -> Reach {
        match self {
            Reach::Above => Reach::Below,
            Reach::Below => Reach::Above,
            Reach::Through => Reach::Through,
        }
    }
}

/// A bounded subtraction may itself be cut by planes or finite voids. Resolve those
/// names once, before visibility removes individual members of a group.
/// Only one level is valid: trimmer -> finite cutter -> solid.
#[derive(Default)]
pub(super) struct ToolTrims {
    pub(super) tools: BTreeMap<usize, Vec<usize>>,
    pub(super) trimmers: BTreeSet<usize>,
}

impl ToolTrims {
    pub(super) fn read(forms: &[Form]) -> Result<Self, String> {
        let mut plan = Self::default();
        if !forms.iter().any(|f| f.void && !f.group.is_empty()) {
            return Ok(plan);
        }
        let solids: BTreeSet<_> = forms.iter().filter(|f| !f.void).map(|f| f.group.as_str()).collect();
        let mut names = BTreeMap::<&str, Vec<usize>>::new();
        for (i, f) in forms.iter().enumerate().filter(|(_, f)| f.void && !f.group.is_empty()) {
            if f.cuts() != Cuts::Forms || f.reach.is_some() || f.inside || solids.contains(f.group.as_str()) {
                return Err(format!("form {}: give the cutter its own name, distinct from a solid form's group", i + 1));
            }
            names.entry(&f.group).or_default().push(i);
            plan.tools.insert(i, Vec::new());
        }
        let mut remaining = MAX_FORMS;
        for (i, f) in forms.iter().enumerate() {
            if !f.cut_groups.iter().any(|g| names.contains_key(g.as_str())) {
                continue;
            }
            if !f.repeat.is_empty() {
                return Err(format!("form {}: a void trimming another cutter cannot repeat", i + 1));
            }
            // A finite trimmer can leave either side of its boundary, with
            // no group of its own. Endless trimmers must be subtractive half-spaces.
            let half_space = matches!(f.reach, Some(Reach::Above | Reach::Below))
                && f.boundary().next().is_none()
                && f.mesh.is_empty()
                && f.polyhedron.is_none();
            if !f.void || f.cuts() != Cuts::Forms || !f.group.is_empty() || f.reach.is_some() && (!half_space || f.inside) {
                return Err(format!("form {}: trim a named cutter with an unnamed finite void or a half-space", i + 1));
            }
            let mut seen = BTreeSet::new();
            for name in &f.cut_groups {
                let Some(tools) = names.get(name.as_str()) else {
                    return Err(format!("form {}: a void trimming cutters cannot also target group `{name}`", i + 1));
                };
                if !seen.insert(name) || tools.last().is_none_or(|&k| k >= i) {
                    return Err(format!("form {}: name each preceding cutter group just once", i + 1));
                }
                remaining = remaining.checked_sub(tools.len()).ok_or("too many cutter-trimmer pairs")?;
                for k in tools {
                    plan.tools.entry(*k).or_default().push(i);
                }
            }
            plan.trimmers.insert(i);
        }
        if let Some((i, _)) = plan.tools.iter().find(|(_, trims)| trims.is_empty()) {
            return Err(format!("form {}: `group` names a solid form's group or a cutter trimmed by a later void", i + 1));
        }
        Ok(plan)
    }
}

impl Form {
    /// Untargeted cuts apply to solids alone. A cutter may be named only by
    /// the trimmers checked above.
    pub(super) fn takes(&self, solid: &Form) -> bool {
        if solid.void {
            // Preview may inspect an invalid draft before validation. A trimmer
            // must point to a finite cutter and cannot be a named cutter itself.
            self.group.is_empty()
                && solid.reach.is_none()
                && solid.cuts() == Cuts::Forms
                && !solid.inside
                && !solid.group.is_empty()
                && self.cut_groups.contains(&solid.group)
        } else {
            self.cut_groups.is_empty() || self.cut_groups.contains(&solid.group)
        }
    }

    /// Its groups and its reach; `before`, the forms listed before it.
    pub(super) fn check_cutting(&self, before: &[Form], plan: &ToolTrims) -> Result<(), String> {
        let named = |name: &String| !name.trim().is_empty() && name.chars().count() <= MAX_TEXT;
        if !self.group.is_empty() && (self.void && !plan.tools.contains_key(&before.len()) || !named(&self.group)) {
            return Err(format!("`group` names a solid form's group for the voids that cut it, up to {MAX_TEXT} characters"));
        }
        if !self.cut_groups.is_empty() {
            if !self.void || self.cuts().host() {
                return Err("`cut_groups` says which forms a void cuts: give it to a void with `cuts: \"forms\"`".into());
            }
            if self.cut_groups.len() > MAX_FORMS {
                return Err(format!("it cuts {} groups, more than {MAX_FORMS}", self.cut_groups.len()));
            }
            if !plan.trimmers.contains(&before.len())
                && let Some(name) = self.cut_groups.iter().find(|name| !before.iter().any(|f| !f.void && f.group == **name))
            {
                return Err(format!("it cuts group `{name}`, which no solid form listed before it is in"));
            }
        }
        if self.inside && (!self.void || self.cuts().host()) {
            return Err("`inside` is for a void that cuts forms alone: give it `cuts: \"forms\"`".into());
        }
        let Some(reach) = self.reach else { return Ok(()) };
        if !self.void || self.cuts().host() {
            return Err("`reach` is for a void that cuts forms alone: give it `cuts: \"forms\"`".into());
        }
        if self.kind() != forms::FormKind::Extrusion || self.faceted() || self.end_radius.is_some() {
            return Err("`reach` is for an extruded void".into());
        }
        let unset = |e: &Expr| *e == Expr::default();
        match reach {
            Reach::Above if !unset(&self.to) => Err("a void that reaches above starts at its `from` and has no `to`".into()),
            Reach::Below if !unset(&self.from) => Err("a void that reaches below ends at its `to` and has no `from`".into()),
            Reach::Through if !unset(&self.from) || !unset(&self.to) => Err("a void that reaches through has no `from` or `to`".into()),
            _ => Ok(()),
        }
    }
}

/// The box round everything `points` gives.
pub(super) fn round<'a>(points: impl Iterator<Item = &'a P3>) -> Option<[P3; 2]> {
    points.fold(None, |all, p| {
        let [lo, hi] = all.unwrap_or([*p, *p]);
        Some([std::array::from_fn(|k| f64::min(lo[k], p[k])), std::array::from_fn(|k| f64::max(hi[k], p[k]))])
    })
}

impl Frame {
    /// The box round `bounds` in these axes, none where they lie flat.
    fn box_of(&self, [lo, hi]: [P3; 2]) -> Option<[P3; 2]> {
        let across = [cross(self.y, self.z), cross(self.z, self.x), cross(self.x, self.y)];
        let volume = dot(self.x, across[0]);
        let own = |p: P3| across.map(|n| dot(crate::view3d::sub(p, self.origin), n) / volume);
        let corners: [P3; 8] = std::array::from_fn(|i| own(std::array::from_fn(|k| if i >> k & 1 == 0 { lo[k] } else { hi[k] })));
        corners.iter().flatten().all(|v| v.is_finite()).then(|| round(corners.iter())).flatten()
    }
}

impl ObjectDefinition {
    /// Void `form`, which has no end, long enough for what stands in `around`. None where it isn't there or passes it by.
    pub(super) fn endless<'a>(
        &'a self,
        form: &'a Form,
        reach: Reach,
        around: [P3; 2],
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<Vec<[P3; 3]>>, String> {
        let mut num = |e: &'a Expr| number(e, values, read);
        if let Some(v) = &form.visible
            && num(v)? == 0.0
        {
            return Ok(None);
        }
        let frame = self.frame(&form.host).map_err(|e| format!("its host: {e}"))?;
        let frame = form.placement(&mut num)?.map_or(frame, |axes| axes.holding(frame));
        let [lo, hi] = frame.box_of(around).ok_or("its transforms leave its plane no direction")?;
        let past = |k: usize| (hi[k] - lo[k]) * 0.01 + 1.;
        let (below, above) = (lo[2] - past(2), hi[2] + past(2));
        let (from, to) = match reach {
            Reach::Above => (num(&form.from)?.max(below), above),
            Reach::Below => (below, num(&form.to)?.min(above)),
            Reach::Through => (below, above),
        };
        if from >= to {
            // Nothing is inside a body that isn't there.
            return Ok(form.inside.then(Vec::new));
        }
        let regions = if form.boundary().next().is_some() {
            form.profile_with_cap(&mut num)?.0
        } else {
            // With no sketch it takes the whole plane.
            let ([left, right], [front, back]) = ([lo[0] - past(0), hi[0] + past(0)], [lo[1] - past(1), hi[1] + past(1)]);
            vec![Region { outer: vec![P2(left, front), P2(right, front), P2(right, back), P2(left, back)], holes: Vec::new() }]
        };
        let (tris, _) = sweep(&regions, from, to, &frame)?;
        transform::within(&tris)?;
        Ok(Some(tris))
    }

    /// Void `i`, which has no end, as it passes the solids it cuts before any does.
    pub(super) fn endless_piece<'a>(
        &'a self,
        i: usize,
        reach: Reach,
        values: &BTreeMap<String, Val>,
        read: &mut HashMap<&'a str, Result<Node, String>>,
    ) -> Result<Option<Piece>, String> {
        let form = &self.forms[i];
        let mut around: Option<[P3; 2]> = None;
        for (j, _) in self.forms[..i].iter().enumerate().filter(|(_, solid)| form.takes(solid)) {
            if let Some(piece) = self.solid(j, values, read)? {
                around = round(around.iter().flatten().chain(piece.tris.iter().flatten()));
            }
        }
        let Some(tris) =
            around.map(|around| self.endless(form, reach, around, values, read)).transpose()?.flatten().filter(|tris| !tris.is_empty())
        else {
            return Ok(None);
        };
        let (bottom, top) = heights(&tris);
        let outline = geom::hull(tris.iter().flatten().map(|p| P2(p[0], p[1])).collect());
        Ok(Some(Piece {
            caps: tris.len(),
            tris,
            outline,
            holes: Vec::new(),
            bottom,
            top,
            material: String::new(),
            round: false,
            surface: false,
            no_volume: false,
            shadow: Default::default(),
            tint: None,
            texture_map: None,
            vis: None,
            layer: None,
        }))
    }
}

impl Piece {
    /// Draw its outline from above no further than what a cut left of it.
    pub(super) fn trim_outline(&mut self) {
        let left = geom::hull(self.tris.iter().flatten().map(|p| P2(p[0], p[1])).collect());
        let sides: Vec<(P2, P2)> = geom::ring_edges(&left).filter(|(a, b)| a.dist(*b) > 1e-6).map(|(a, b)| (a, (b - a).unit())).collect();
        if sides.len() < 3 {
            return;
        }
        for ring in std::iter::once(&mut self.outline).chain(&mut self.holes) {
            for &(a, along) in &sides {
                if ring.iter().any(|p| along.cross(*p - a) < -1e-6) {
                    *ring = geom::clip(ring, |p| along.cross(p - a));
                }
            }
        }
        self.holes.retain(|ring| ring.len() > 2 && geom::area(ring).abs() > 1e-6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(forms: Value) -> ObjectDefinition {
        serde_json::from_value(json!({"types":{"Base":{}},"parameters":[{"name":"H","instance":true,"value":100},
            {"name":"T","kind":"angle","instance":true,"value":0}], "forms":forms}))
        .unwrap()
    }

    fn built(forms: Value, sizes: Value) -> Result<Vec<Piece>, String> {
        let f = object(forms);
        f.check(&|_| true)?;
        let values = f.values("Base", &serde_json::from_value(sizes).unwrap())?;
        let pieces = f.pieces(&values)?;
        if let Some([lo, hi]) = f.conservative_bounds(&values) {
            assert!(pieces.iter().flat_map(|p| p.tris.iter().flatten()).all(|p| (0..3).all(|k| lo[k] <= p[k] && p[k] <= hi[k])));
        }
        Ok(pieces)
    }

    /// Its volume over its own box's, and that box.
    fn filled(p: &Piece) -> (f64, [P3; 2]) {
        let [lo, hi] = round(p.tris.iter().flatten()).unwrap();
        let volume = p.tris.iter().map(|[a, b, c]| dot(*a, cross(*b, *c))).sum::<f64>() / 6.;
        (volume / (0..3).map(|k| hi[k] - lo[k]).product::<f64>(), [lo, hi])
    }

    fn block(x: f64, group: &str) -> Value {
        json!({"profile":[[x,0],[x + 100.,0],[x + 100.,100],[x,100]],"to":200,"group":group})
    }

    fn near(p: &Piece, share: f64, lo: P3, hi: P3) {
        let (found, [a, b]) = filled(p);
        let same = |p: P3, q: P3| (0..3).all(|k| (p[k] - q[k]).abs() < 1e-6);
        assert!((found - share).abs() < 1e-9 && same(a, lo) && same(b, hi), "{found} of {a:?} {b:?}");
    }

    #[test]
    fn form_arrays_repeat_a_finite_subtraction_only_on_its_preceding_groups() {
        let cutter = json!({"void":true,"cuts":"forms","cut_groups":["slat"],
            "profile":[[10,10],[20,10],[20,20],[10,20]],"from":-1,"to":201,
            "repeat":[["H / 50",30,0,0],[2,0,40,0]]});
        let forms = json!([block(0., "slat"), block(0., "other"), cutter, block(0., "slat")]);
        for count in [1, 2, 3] {
            let pieces = built(forms.clone(), json!({"H":count*50})).unwrap();
            assert_eq!(pieces.len(), 3);
            near(&pieces[0], 1. - 0.02 * f64::from(count), [0.; 3], [100., 100., 200.]);
            for piece in &pieces[1..] {
                near(piece, 1., [0.; 3], [100., 100., 200.]);
            }
        }
        let f = object(forms);
        let values = f.values("Base", &BTreeMap::new()).unwrap();
        let selection = f.solid(2, &values, &mut HashMap::new()).unwrap().unwrap();
        assert_eq!(round(selection.tris.iter().flatten()), Some([[10., 10., -1.], [50., 60., 201.]]));
    }

    #[test]
    fn form_arrays_reject_ambiguous_cutters_and_excessive_counts() {
        let tool = json!({"void":true,"cuts":"forms","repeat":[[2,30,0,0]],
            "profile":[[5,5],[15,5],[15,15],[5,15]],"to":50});
        for extra in
            [json!({"cuts":"host"}), json!({"cuts":"both"}), json!({"inside":true}), json!({"reach":"below"}), json!({"group":"tool"})]
        {
            let mut bad = tool.clone();
            bad.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            assert!(built(json!([block(0., "edge"), bad]), json!({})).is_err());
        }
        let mut trim = tool.clone();
        trim["cut_groups"] = json!(["tool"]);
        let mut root = tool.clone();
        root["group"] = json!("tool");
        root.as_object_mut().unwrap().remove("repeat");
        assert!(built(json!([block(0., "edge"), root, trim]), json!({})).unwrap_err().contains("trimming another cutter"));
        let mut bad = tool;
        bad["repeat"] = json!([[256, 30, 0, 0], [17, 0, 30, 0]]);
        assert!(built(json!([block(0., "edge"), bad]), json!({})).unwrap_err().contains("invalid array count"));
    }

    #[test]
    fn prism_sheet_only_equal_bounds_make_a_single_face_and_an_unmarked_body_still_fails() {
        let mut forms = json!([{"profile":[[0,0],[100,0],[100,100],[0,100]],"from":"100 + min(0,H - 100)",
            "to":"100 + max(0,H - 100)","allow_surface":true}]);
        let flat = built(forms.clone(), json!({})).unwrap().remove(0);
        assert!(flat.surface && !flat.fills());
        assert_eq!((flat.caps, flat.tris.len()), (2, 2));
        for h in [80, 120] {
            let solid = built(forms.clone(), json!({"H":h})).unwrap().remove(0);
            assert!(solid.fills() && !solid.surface);
            assert_eq!((solid.bottom, solid.top), (f64::from(h.min(100)), f64::from(h.max(100))));
        }
        forms[0]["allow_surface"] = json!(false);
        assert!(built(forms, json!({})).unwrap_err().contains("sweeps nothing"));
    }

    #[test]
    fn bounded_group_difference_clips_the_cutters_before_subtracting_and_tracks_parameters() {
        let cutter = |x: i32, name: &str| {
            json!({
                "profile":[[x,25],[x+20,25],[x+20,75],[x,75]],"from":-20,"to":220,
                "void":true,"cuts":"forms","group":name,"cut_groups":["base"]
            })
        };
        let forms = json!([
            block(0., "base"), block(150., "untouched"),
            cutter(20, "left"),cutter(60, "right"),
            {"void":true,"cuts":"forms","cut_groups":["left","right"],"plane":"xy","reach":"below","to":20},
            {"void":true,"cuts":"forms","cut_groups":["left","right"],"plane":"xy","reach":"above","from":"H"},
            {"void":true,"cuts":"forms","cut_groups":["left"],"plane":"yz","reach":"above","from":35},
            {"void":true,"cuts":"forms","cut_groups":["right"],"plane":"yz","reach":"below","to":65}
        ]);
        let original = object(forms);
        let mut saved = serde_json::to_value(original).unwrap();
        let data = saved["forms"].take();
        for height in [10., 100., 160.] {
            let pieces = built(data.clone(), json!({"H":height})).unwrap();
            assert_eq!(pieces.len(), 2);
            let kept = 1. - 2. * 15. * 50. * (height - 20.0_f64).max(0.) / 2_000_000.;
            near(&pieces[0], kept, [0., 0., 0.], [100., 100., 200.]);
            near(&pieces[1], 1., [150., 0., 0.], [250., 100., 200.]);
        }
    }

    #[test]
    fn bounded_group_difference_editor_copies_and_pastes_keep_their_own_planes() {
        use crate::object::constraints::Copying;
        let f = object(json!([
            block(0., "base"),
            {"profile":[[20,20],[80,20],[80,80],[20,80]],"from":-20,"to":220,
                "void":true,"cuts":"forms","group":"blade","cut_groups":["base"]},
            {"void":true,"cuts":"forms","cut_groups":["blade"],"reach":"above","from":100}
        ]));
        let copy = |forms| Copying { forms, ..Default::default() };
        let direct = f.copies(&copy(vec![0, 1, 2])).unwrap();
        let clip = f.clip(&copy(vec![2, 0, 1])).unwrap();
        let pasted = f.paste(&clip).unwrap();
        assert_ne!(direct.forms[1].group, pasted.forms[1].group);
        for (mut made, interleave) in [(direct, true), (pasted, false)] {
            let forms = &mut made.forms;
            assert_ne!(forms[0].group, "base");
            assert_ne!(forms[1].group, "blade");
            assert_eq!(forms[1].cut_groups[0], forms[0].group);
            assert_eq!(forms[2].cut_groups[0], forms[1].group);
            forms[2].from = Expr::Number(50.);
            let mut work = f.clone();
            if interleave {
                // Both editors put each duplicate directly after its source.
                work.forms = f.forms.iter().zip(forms).flat_map(|(a, b)| [a.clone(), b.clone()]).collect();
            } else {
                work.forms.extend(forms.iter().cloned());
            }
            work.check(&|_| true).unwrap();
            let pieces = work.pieces(&work.values("Base", &BTreeMap::new()).unwrap()).unwrap();
            assert_eq!(pieces.len(), 2);
            near(&pieces[0], 0.82, [0., 0., 0.], [100., 100., 200.]);
            near(&pieces[1], 0.91, [0., 0., 0.], [100., 100., 200.]);
        }
        let one = f.copies(&copy(vec![2])).unwrap();
        assert_eq!(one.forms[0].cut_groups, ["blade"]);
    }

    #[test]
    fn bounded_group_difference_one_finite_void_trims_two_tools_only_once() {
        let cutter = |x: i32, name: &str| {
            json!({
                "profile":[[x,25],[x+20,25],[x+20,75],[x,75]],"from":-20,"to":220,
                "void":true,"cuts":"forms","group":name,"cut_groups":["base"]
            })
        };
        let forms = json!([block(0., "base"),block(150., "untouched"),cutter(10, "left"),cutter(70, "right"),
            {"void":true,"cuts":"forms","cut_groups":["left","right"],"from":30,"to":"H","visible":"T > 0",
             "profile":[[-10,10],[110,10],[110,90],[-10,90]]}
        ]);
        let mut data = serde_json::to_value(object(forms)).unwrap()["forms"].clone();
        for (height, enabled, restored) in [(90., 0., 0.), (90., 1., 60.), (170., 1., 140.)] {
            let pieces = built(data.clone(), json!({"H":height,"T":enabled})).unwrap();
            assert_eq!(pieces.len(), 2);
            near(&pieces[0], 1. - 2. * 20. * 50. * (200. - restored) / 2_000_000., [0., 0., 0.], [100., 100., 200.]);
            near(&pieces[1], 1., [150., 0., 0.], [250., 100., 200.]);
        }
        data[4]["inside"] = json!(true);
        for (height, enabled, removed) in [(90., 0., 200.), (90., 1., 60.), (170., 1., 140.)] {
            let pieces = built(data.clone(), json!({"H":height,"T":enabled})).unwrap();
            assert_eq!(pieces.len(), 2);
            near(&pieces[0], 1. - 2. * 20. * 50. * removed / 2_000_000., [0., 0., 0.], [100., 100., 200.]);
            near(&pieces[1], 1., [150., 0., 0.], [250., 100., 200.]);
        }
    }

    #[test]
    fn bounded_group_difference_rejects_missing_ambiguous_and_recursive_targets() {
        let base = block(0., "base");
        let body = json!({"profile":[[20,20],[80,20],[80,80],[20,80]],"to":100,
            "void":true,"cuts":"forms","group":"blade","cut_groups":["base"]});
        let plane = json!({"void":true,"cuts":"forms","cut_groups":["blade"],"reach":"above","from":20});
        let rejected = |forms| assert!(object(forms).check(&|_| true).is_err());
        rejected(json!([base, body]));
        rejected(json!([base, plane, body]));
        let mut unbounded = plane.clone();
        unbounded["inside"] = json!(true);
        rejected(json!([base, body, unbounded]));
        rejected(json!([base, body, block(100., "blade"), plane]));
        for targets in [json!(["blade", "missing"]), json!(["base", "blade"]), json!(["blade", "blade"])] {
            let mut bad = plane.clone();
            bad["cut_groups"] = targets;
            rejected(json!([base, body, bad]));
        }
        let mut recursive = body.clone();
        recursive["cut_groups"] = json!(["blade"]);
        rejected(json!([base, body, recursive, plane]));
        let mut host = plane.clone();
        host["cuts"] = json!("host");
        rejected(json!([base, body, host]));
    }

    #[test]
    fn a_void_cuts_the_groups_it_names() {
        let hole = |groups: Value| json!({"profile":[[-10,-10],[500,-10],[500,50],[-10,50]],"to":300,"from":-10,"void":true,"cuts":"forms","cut_groups":groups});
        let mut row = block(400., "far");
        row["repeat"] = json!([[2, 200, 0, 0]]);
        let forms = |groups: Value| json!([block(0., "near"), block(200., ""), row, hole(groups), block(0., "near")]);
        let half = |groups: Value| built(forms(groups), json!({})).unwrap().iter().map(|p| filled(p).1[0][1]).collect::<Vec<_>>();
        assert_eq!(half(json!([])), [50., 50., 50., 0., 0.]);
        assert_eq!(half(json!(["near"])), [50., 0., 0., 0., 0.]);
        assert_eq!(half(json!(["far", "near"])), [50., 0., 50., 0., 0.]);
        for (form, why) in [
            (hole(json!(["none"])), "group `none`, which no solid form listed before it is in"),
            (json!({"profile":[[0,0],[1,0],[1,1]],"to":1,"cut_groups":["near"]}), "give it to a void"),
            (json!({"profile":[[0,0],[1,0],[1,1]],"to":1,"void":true,"cut_groups":["near"]}), "`cuts: \"forms\"`"),
            (json!({"profile":[[0,0],[1,0],[1,1]],"to":1,"void":true,"cuts":"forms","group":"near"}), "a solid form's group"),
            (json!({"profile":[[0,0],[1,0],[1,1]],"to":1,"group":" "}), "a solid form's group"),
        ] {
            let error = built(json!([block(0., "near"), form]), json!({})).unwrap_err();
            assert!(error.contains(why) && error.starts_with("form 2"), "{error}");
        }
        // One that passes only what it doesn't name is worth a word.
        let away = object(json!([block(0., "near"), block(900., "far"), hole(json!(["far"]))]));
        assert!(away.problems(&|_| true).1.iter().any(|w| w.contains("it cuts nothing")));
    }

    #[test]
    fn repeated_open_surfaces_meet_the_same_two_cutting_planes() {
        let forms = json!([
            {"group":"row","allow_surface":true,"repeat":[[4,100,0,0]],
             "polyhedron":{"points":[[0,0,0],[100,0,0],[100,0,75],[0,0,75]],"faces":[[[0,1,2]],[[0,2,3]]]}},
            {"void":true,"cuts":"forms","cut_groups":["row"],"plane":"yz","reach":"below","to":50},
            {"void":true,"cuts":"forms","cut_groups":["row"],"plane":"yz","reach":"above","from":"H + 50"}
        ]);
        for (height, intervals) in [(100, vec![(50., 100.), (100., 150.)]), (200, vec![(50., 100.), (100., 200.), (200., 250.)])] {
            let pieces = built(forms.clone(), json!({"H":height})).unwrap();
            assert_eq!(pieces.len(), intervals.len());
            for (p, (left, right)) in pieces.iter().zip(intervals) {
                assert!(p.surface && !p.fills());
                let [lo, hi] = round(p.tris.iter().flatten()).unwrap();
                assert!((lo[0] - left).abs() < 1e-6 && (hi[0] - right).abs() < 1e-6, "{lo:?} {hi:?}");
                let area =
                    p.tris.iter().map(|[a, b, c]| ((b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2])).abs() * 0.5).sum::<f64>();
                assert!((area - 75. * (right - left)).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn a_void_without_an_end_takes_all_beyond_its_plane() {
        let cut = |more: Value| {
            let mut form = json!({"void":true,"cuts":"forms"});
            form.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!([block(0., ""), form])
        };
        let one = |more: Value, sizes: Value| built(cut(more), sizes).unwrap().try_into().map(|[p]: [Piece; 1]| p).ok();
        let whole = [100., 100., 200.];
        // Along each axis, whichever way its plane looks.
        near(&one(json!({"reach":"above","from":"H"}), json!({})).unwrap(), 1., [0.; 3], [100., 100., 100.]);
        near(&one(json!({"reach":"below","to":"H"}), json!({"H":60})).unwrap(), 1., [0., 0., 60.], whole);
        near(&one(json!({"plane":"xz","reach":"above","from":"H / 4"}), json!({})).unwrap(), 1., [0.; 3], [100., 25., 200.]);
        near(&one(json!({"plane":"xz","reach":"below","to":"H / 4"}), json!({})).unwrap(), 1., [0., 25., 0.], whole);
        near(&one(json!({"plane":"yz","reach":"above","from":"H / 4"}), json!({})).unwrap(), 1., [0.; 3], [25., 100., 200.]);
        // Past it, or not there, it leaves the form as it was. Short of it, nothing is left.
        for (more, sizes) in [
            (json!({"reach":"above","from":"H"}), json!({"H":1e8})),
            (json!({"reach":"below","to":"H"}), json!({"H":-1e8})),
            (json!({"reach":"above","visible":"H > 100"}), json!({})),
        ] {
            near(&one(more, sizes).unwrap(), 1., [0.; 3], whole);
        }
        assert!(one(json!({"reach":"above","from":"H"}), json!({"H":-1e8})).is_none());
        // A turned plane through the middle of the form takes half of it, and the plan ends where it does.
        let turned = |degrees: Value| json!({"reach":"above","transforms":[{"turn":{"axis":[0,1,0],"origin":[50,0,"H"],"degrees":degrees}},{"move":[0,0,"H"]}]});
        near(&one(turned(json!("T")), json!({"T":45})).unwrap(), 1. / 1.5, [0.; 3], [100., 100., 150.]);
        near(&one(turned(json!("T")), json!({"T":-45})).unwrap(), 1. / 1.5, [0.; 3], [100., 100., 150.]);
        let upright = one(turned(json!(90)), json!({})).unwrap();
        near(&upright, 1., [0.; 3], [50., 100., 200.]);
        assert!((geom::area(&upright.outline) - 5000.).abs() < 1e-6, "{:?}", upright.outline);
        // Stretched and mirrored axes keep the side it takes.
        let scaled =
            |from: f64| json!({"reach":"above","from":from,"transforms":[{"scale":{"axis":[0,0,1],"origin":[0,0,0],"by":"H / 10"}}]});
        near(&one(scaled(10.), json!({})).unwrap(), 1., [0.; 3], [100., 100., 100.]);
        near(&one(scaled(-10.), json!({"H":-100})).unwrap(), 1., [0., 0., 100.], whole);
        near(&one(scaled(10.), json!({"H":-100})).unwrap(), 1., [0.; 3], whole);
        // With a sketch it is a shaft, open at both ends or one.
        let square = json!([[25, 25], [75, 25], [75, 75], [25, 75]]);
        near(&one(json!({"reach":"through","profile":square}), json!({})).unwrap(), 0.75, [0.; 3], whole);
        near(&one(json!({"reach":"below","to":"H","profile":square}), json!({})).unwrap(), 0.875, [0.; 3], whole);
    }

    #[test]
    fn object_capacity_repeated_cuts_preserve_the_volume_groups_and_final_intersection() {
        let mut forms = vec![block(0., "panel"), block(0., "other")];
        for i in 0..40 {
            let x = 2 * i + 1;
            forms.push(json!({"void":true,"cuts":"forms","cut_groups":["panel"],"reach":"through",
                "profile":[[x,10],[x+1,10],[x+1,"H-10"],[x,"H-10"]]}));
        }
        let pieces = built(json!(forms), json!({})).unwrap();
        near(&pieces[0], 0.68, [0.; 3], [100., 100., 200.]);
        near(&pieces[1], 1., [0.; 3], [100., 100., 200.]);
        // Keep only the left half, including exactly 25 slots with the edited height.
        forms.push(json!({"void":true,"cuts":"forms","cut_groups":["panel"],"inside":true,"reach":"through",
            "profile":[[-1,-1],[50,-1],[50,101],[-1,101]]}));
        let pieces = built(json!(forms), json!({"H":80})).unwrap();
        near(&pieces[0], 0.7, [0.; 3], [50., 100., 200.]);
        near(&pieces[1], 1., [0.; 3], [100., 100., 200.]);
    }

    #[test]
    fn a_void_may_leave_only_what_is_inside_it() {
        let forms = |more: Value| {
            let mut form = json!({"void":true,"cuts":"forms","inside":true});
            form.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!([block(0., "a"), form, block(0., "b")])
        };
        let square = json!([[25, 25], [175, 25], [175, 75], [25, 75]]);
        let one = |more: Value, sizes: Value| {
            let mut pieces = built(forms(more), sizes).unwrap();
            near(&pieces.pop().unwrap(), 1., [0.; 3], [100., 100., 200.]);
            assert!(pieces.len() < 2);
            pieces.pop()
        };
        let kept = one(json!({"profile":square,"from":50,"to":"H"}), json!({})).unwrap();
        near(&kept, 1., [25., 25., 50.], [100., 75., 100.]);
        assert!((geom::area(&kept.outline) - 3750.).abs() < 1e-6, "{:?}", kept.outline);
        near(&one(json!({"profile":square,"reach":"above","from":"H"}), json!({})).unwrap(), 1., [25., 25., 100.], [100., 75., 200.]);
        // Away from the form it leaves nothing, and one that isn't there leaves all.
        assert!(one(json!({"profile":square,"from":300,"to":400}), json!({})).is_none());
        assert!(one(json!({"profile":square,"reach":"above","from":"H"}), json!({"H":1e8})).is_none());
        near(&one(json!({"profile":square,"to":10,"visible":"H > 100"}), json!({})).unwrap(), 1., [0.; 3], [100., 100., 200.]);
        // A surface keeps the faces inside.
        let sheet = json!([{"profile":[[0,0],[100,0],[100,100],[0,100]],"from":60,"to":60,"allow_surface":true},
            {"profile":square,"to":100,"void":true,"cuts":"forms","inside":true}]);
        let [lo, hi] = round(built(sheet, json!({})).unwrap()[0].tris.iter().flatten()).unwrap();
        assert_eq!((lo, hi), ([25., 25., 60.], [100., 75., 60.]));
        for more in [json!({"cuts":"both"}), json!({"void":false,"cuts":null})] {
            let mut more = more;
            more["profile"] = square.clone();
            more["to"] = json!(1);
            assert!(built(forms(more), json!({})).unwrap_err().contains("`inside` is for a void that cuts forms alone"));
        }
    }

    #[test]
    fn a_reach_leaves_no_end_to_say() {
        for (more, why) in [
            (json!({"reach":"above","to":5}), "has no `to`"),
            (json!({"reach":"below","from":"H"}), "has no `from`"),
            (json!({"reach":"through","to":1}), "has no `from` or `to`"),
            (json!({"reach":"above","cuts":"both"}), "`cuts: \"forms\"`"),
            (json!({"reach":"above","void":false,"cuts":null}), "for a void"),
            (json!({"reach":"above","profile":[[0,0],[1,0],[1,1]],"axis":[[0,0],[0,1]]}), "an extruded void"),
            (json!({}), "it takes a `sketch`"),
        ] {
            let mut form = json!({"void":true,"cuts":"forms"});
            form.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let error = built(json!([block(0., ""), form]), json!({})).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        // A file keeps them, the plane's shorthand told from its host's side.
        let form = json!({"plane":"xz","reach":"above","from":25,"void":true,"cuts":"forms","cut_groups":["a"]});
        let f = object(json!([block(0., "a"), form]));
        assert_eq!((f.forms[1].reach, &f.forms[1].to), (Some(Reach::Below), &Expr::Number(-25.)));
        let back: ObjectDefinition = serde_json::from_value(serde_json::to_value(&f).unwrap()).unwrap();
        assert_eq!(back, f);
        // Shown alone it is as large as what it cuts, and with nothing to cut it isn't there.
        let values = f.values("Base", &BTreeMap::new()).unwrap();
        let shown = f.solid(1, &values, &mut HashMap::new()).unwrap().unwrap();
        assert!(filled(&shown).1[0][1] == 25. && filled(&shown).1[1][1] < 110.);
        let alone = object(json!([{"reach":"above","void":true,"cuts":"forms"}]));
        assert_eq!(alone.solid(0, &values, &mut HashMap::new()), Ok(None));
    }
}
