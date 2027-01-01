//! Hosted openings. Keep widths, host and sill even without usable panels.
use super::*;
use object_definitions::Shape;
use openarchistudio_core::project_layers::{PlanSymbol, Representation};
mod arch;
mod arched_door;
mod divided;
mod door;
mod handle;
mod paired;
mod panelled;
mod transom;
mod trimmed;
const L: &str = "-Width / 2";
const R: &str = "Width / 2";
const A: &str = "-Width / 2 + Frame";
const B: &str = "Width / 2 - Frame";
const TOP: &str = "Height - Frame";
const BACK: &str = "FrameFace - Depth";
const FACE: &str = "FrameFace";
const FRAME: &str = "FrameFinish";
const PANEL: &str = "PanelFinish";
const DEPTH: [&str; 2] = [BACK, FACE];
const GLASS: [&str; 2] = ["FrameFace - Depth / 2 - Glass / 2", "FrameFace - Depth / 2 + Glass / 2"];

/// A uniform stepped reveal has one rebate at the outer finish, a
/// straight frame seat and a flare towards the other face of the host.
struct SteppedReveal {
    step: f64,
    angle: f64,
    sill: f64,
    clearance: f64,
}

impl SteppedReveal {
    fn read(p: &Params) -> Option<Self> {
        let step = p.get("gs_reveal_right");
        let angle = p.get("gs_reveal_right_angle");
        let sill = match p.get("gs_reveal_type_bottom_int") {
            1. if p.get("gs_reveal_bottom_angle") == 0. => p.get("gs_reveal_bottom"),
            2. => 0.,
            _ => return None,
        };
        let clearance = p.get("gs_reveal_splayed_innerright");
        if p.get("gs_reveal_type_int") != 7.
            || p.get("gs_reveal_uniform") != 1.
            || !(angle > 0. && angle < 85. && step > 0.)
            || step != p.get("gs_reveal_left")
            || step != p.get("gs_reveal_top")
            || step * 2. >= p.get("a")
            || step + sill >= p.get("b")
            || sill < 0.
            || clearance < 0.
        {
            return None;
        }
        Some(Self { step, angle, sill, clearance })
    }

    /// The normal of an XZ sketch points towards negative Y. For a frame
    /// anchored by its back the flare starts on the opposite side.
    fn cut(&self, s: &mut Shape, step: Vec<Value>, seat: Vec<Value>, inner: Vec<Value>, mouth: Vec<Value>) -> bool {
        let back = s.dims.get("BackReveal").is_some();
        let anchor = if back { "BackReveal" } else { "Reveal" };
        if !s.dims[anchor].as_f64().is_some_and(|d| d > 0.) {
            return false;
        }
        s.dims["RevealStep"] = json!(self.step);
        s.dims["RevealAngle"] = json!(self.angle);
        if self.sill > 0. {
            s.dims["RevealSill"] = json!(self.sill);
        }
        if self.clearance > 0. {
            s.dims["RevealClearance"] = json!(self.clearance);
        }
        // Extend beyond the finish so a projecting frame on a thin wall
        // still gives a valid blend. Include that extension in the flare.
        let run = if back { "max(0, Wall Thickness / 2 - FrameFace) + 2" } else { "max(0, Wall Thickness / 2 + FrameFace - Depth) + 2" };
        s.derive([("RevealRun", "length", run), ("RevealFlare", "length", "RevealRun * tan(RevealAngle)")]);
        let (from, to) = if back { ("-Wall Thickness / 2 - 2", BACK) } else { (FACE, "Wall Thickness / 2 + 2") };
        s.forms.push(json!({"plane":"xz","void":true,"cuts":"host","sketch":step,"from":from,"to":to}));
        s.forms.push(json!({"plane":"xz","void":true,"cuts":"host","sketch":seat,"from":BACK,"to":FACE}));
        let (from, to, start, end) =
            if back { (FACE, "FrameFace + RevealRun", mouth, inner) } else { ("FrameFace - Depth - RevealRun", BACK, inner, mouth) };
        s.forms.push(json!({"plane":"xz","void":true,"cuts":"host","sketch":start,"top":end,"from":from,"to":to}));
        true
    }
}

// The width, frame flags, identifier and station move as a unit in the
// wide layout. The library and polygonal wall must use the same fields.
pub(super) fn fields<'a>(db: &Records, v: Data<'a>) -> Result<Data<'a>> {
    match earlier::Layout::read(db) {
        None => Ok(v),
        Some(earlier::Layout::Wide) => {
            earlier::Layout::Wide.header(v, 57)?;
            Ok(Data(&v.0[14..]))
        }
        _ => Err("unsupported library opening layout".into()),
    }
}

/// The station along the host follows the opening's variable-length
/// UTF-16 element ID and 24 bytes of attributes. All placement fields,
/// including the reveal and the height datum, move with that ID.
pub(super) fn station_at(v: Data<'_>) -> Result<usize> {
    let len = v.int(207)?;
    require(len <= 65536, "opening id length")?;
    let at = 211 + 2 * len + 24;
    v.bytes(at, 8)?;
    Ok(at)
}

/// A zero storey-relative height is meaningful. The XY insertion and
/// normal for a polygonal host precede the sill in the same record.
pub(super) fn sill(v: Data<'_>, floor: f64, host_floor: f64) -> Result<(f64, Option<f64>)> {
    sill_at(v, station_at(v)?, floor, host_floor)
}

fn sill_at(v: Data<'_>, at: usize, floor: f64, host_floor: f64) -> Result<(f64, Option<f64>)> {
    let z = v.mm(at + 40)?;
    match v.byte(at + 89)? {
        0 => Ok((z, None)),
        2 => Ok((round(z + floor - host_floor), Some(z))),
        _ => Err("unsupported opening height reference".into()),
    }
}

/// The database link identifies the reference storey. A wall may begin on a different one.
fn place_sill(item: &mut Value, v: Data<'_>, at: usize, datum: &Level, base: f64) -> Result<f64> {
    let (relative, anchor) = sill_at(v, at, datum.elevation, base)?;
    item["sill"] = json!(relative);
    if let Some(offset) = anchor {
        item["sill_anchor"] = json!({"level":native_guid(datum.source),"offset":offset});
    }
    Ok(relative)
}

#[test]
fn sill_anchor_uses_the_linked_storey_even_at_zero_offset() {
    let mut bytes = [0u8; 337];
    let datum = Level { source: 43, name: "Mezzanine".into(), elevation: 4600. };
    let mut item = json!({});
    bytes[207] = 6;
    bytes[336] = 2;
    assert_eq!(place_sill(&mut item, Data(&bytes), 247, &datum, 5100.).unwrap(), -500.);
    assert_eq!(item["sill_anchor"], json!({"level":native_guid(43),"offset":0.0}));
    bytes[287..295].copy_from_slice(&0.375f64.to_le_bytes());
    assert_eq!(place_sill(&mut item, Data(&bytes), 247, &datum, 5100.).unwrap(), -125.);
    assert_eq!(item["sill_anchor"]["offset"], 375.);
    let mut relative = json!({});
    bytes[336] = 0;
    assert_eq!(place_sill(&mut relative, Data(&bytes), 247, &datum, 5100.).unwrap(), 375.);
    assert!(relative.get("sill_anchor").is_none());
    bytes[336] = 1;
    assert!(place_sill(&mut relative, Data(&bytes), 247, &datum, 5100.).is_err());
}

#[test]
fn opening_station_and_sill_follow_the_utf16_element_id() {
    let datum = Level { source: 53, name: "Gallery".into(), elevation: 3800. };
    for label in ["", "W3", "🪟 Bay north"] {
        let mut bytes = vec![0; 207];
        bytes.extend((label.encode_utf16().count() as u32).to_le_bytes());
        bytes.extend(label.encode_utf16().flat_map(u16::to_le_bytes));
        bytes.extend([0; 24]);
        bytes.extend(2.375_f64.to_le_bytes());
        bytes.extend([0; 32]);
        bytes.extend((-0.125_f64).to_le_bytes());
        bytes.extend([0; 41]);
        bytes.push(2);
        let v = Data(&bytes);
        let mut item = json!({});
        assert_eq!(v.mm(station_at(v).unwrap()).unwrap(), 2375.);
        assert_eq!(place_sill(&mut item, v, station_at(v).unwrap(), &datum, 3760.).unwrap(), -85.);
        assert_eq!(item["sill_anchor"], json!({"level":native_guid(53),"offset":-125.}));
        bytes.pop();
        assert!(sill(Data(&bytes), datum.elevation, 3760.).is_err());
        bytes[207..211].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(station_at(Data(&bytes)).is_err());
    }
}

/// Whether the part says how thick its frame is. One measured from the face opposite to the one it opens to is set
/// back by that. A niche and a bare hole have no frame: they stay at the face they open to.
pub(super) fn framed(v: Data<'_>) -> Result<bool> {
    const THICKNESS_IS_PARAMETER: usize = 1 << 5;
    Ok(v.byte(116)? & THICKNESS_IS_PARAMETER != 0)
}

/// A frame with a declared thickness already accounts for the opposite reveal
/// in its script. A surface-mounted assembly without that thickness builds
/// inward from the reference face. Bare cuts (including one-sided recesses)
/// still open to the side of the opening.
fn library_facing(v: Data<'_>, reversed: bool, definition: &Value) -> Result<bool> {
    let mounted = !framed(v)? && definition["forms"].as_array().is_some_and(|forms| forms.iter().any(|form| form["void"] != true));
    let side = v.byte(if mounted { 120 } else { 119 })?;
    Ok((side == 0) ^ reversed)
}

#[test]
fn surface_mounted_openings_follow_the_reference_face_and_keep_the_cut_side_for_niches() {
    let body = json!({"forms":[{"void":true}, {"from":5,"to":65}]});
    let recess = json!({"forms":[{"void":true}]});
    for side in [0, 1] {
        let mut bytes = [0; 121];
        bytes[119] = side;
        bytes[120] = 1 - side;
        for reversed in [false, true] {
            bytes[116] = 0;
            assert_eq!(library_facing(Data(&bytes), reversed, &body).unwrap(), (side == 1) ^ reversed);
            assert_eq!(library_facing(Data(&bytes), reversed, &recess).unwrap(), (side == 0) ^ reversed);
            bytes[116] = 32;
            assert_eq!(library_facing(Data(&bytes), reversed, &body).unwrap(), (side == 0) ^ reversed);
        }
    }
}

/// A frame or swing pen is a fallback for an opening without library ink.
/// Setting a placement pen would override every PEN expression in the plan,
/// including subsequent edits to the inputs that drive those expressions.
fn library_symbol(definition: &Value, fallback: Option<u8>) -> PlanSymbol {
    let drawn = objects::Drawn::of(definition);
    let display = if drawn.symbolic { Representation::Symbolic } else { Representation::Projected };
    let pen = if drawn.pens { None } else { fallback };
    PlanSymbol { display, pen, ..Default::default() }
}

#[test]
fn opening_symbol_pens_take_precedence_over_a_frame_hint() {
    let def = json!({"symbols":[
        {"line":[[0,0],[100,0]],"pen":"Outline"},
        {"line":[[0,8],[100,8]],"pen":14}
    ]});
    let symbol = library_symbol(&def, Some(12));
    assert_eq!(symbol.display, Representation::Symbolic);
    assert_eq!(symbol.pen, None);
    assert_eq!(library_symbol(&json!({"symbols":[{"line":[[0,0],[100,0]],"pen":"Outline"}]}), Some(12)).pen, None);
    assert_eq!(library_symbol(&json!({"symbols":[{"line":[[0,0],[100,0]]}]}), Some(12)).pen, Some(12));
    let projected = library_symbol(&json!({}), Some(12));
    assert_eq!(projected.display, Representation::Projected);
    assert_eq!(projected.pen, Some(12));
}

impl Project<'_> {
    pub(super) fn opening(&mut self, id: Id, v: Data<'_>, kind: &str, floor: i32) -> Result<()> {
        let earlier = earlier::Layout::read(self.db);
        let (size, at) = match earlier {
            Some(layout) => layout.opening(v)?,
            None => (123, station_at(v)?),
        };
        // Earlier files can lack a single resolved library part. Keep
        // their measured host opening even without a parameter table.
        let part = self.db.link(v, "part");
        let params = part.clone().and_then(|part| Params::placed(self.db, id, part, kind));
        let p = match params {
            Ok(p) => p,
            Err(why) if earlier.is_some() => {
                self.report.partial(id, &why);
                Params::default()
            }
            Err(why) => return Err(why),
        };
        let wall_id = self.db.link(v, "wall")?;
        let host = self.walls.get(&wall_id).ok_or("missing host wall")?;
        let [width, height] = v.point(size)?;
        let offset = if let Some(&station) = host.offsets.get(&id) {
            station
        } else if host.reversed {
            host.length - v.mm(at)?
        } else {
            v.mm(at)?
        };
        require(width > 0. && height > 0., "opening size")?;
        let window = kind == "window";
        let level = &self.levels[&host.level];
        let mut item = json!({"wall":host.id,"offset":offset,"level":native_guid(level.source)});
        let mut dims = json!({"Width":width,"Height":height});
        let z = place_sill(&mut item, v, at, &self.levels[&floor], level.elevation + host.base_offset)?;
        if window {
            dims["Sill Height"] = json!(z);
        }
        if (!window || earlier.is_some()) && v.byte(size - 5)? != 0 {
            item["flip_hand"] = json!(true);
        }
        // A library's opening lines may have a separate, very fine pen.
        let symbol_pen = if !p.panels.is_empty() { p.get(if window { "gs_frame_pen" } else { "or_oplinepen" }) as usize } else { 0 };
        let pen = (1..=255).contains(&symbol_pen).then_some(symbol_pen as u8);
        // Validate against the same section that will evaluate the insert after placement.
        let model = &self.session.model;
        let thickness = model.opening_depth_at(model.wall(native_guid(wall_id)).ok_or("missing host wall")?, offset);
        let attributes = super::library_objects::Attributes { surfaces: &self.surfaces, lines: &self.line_types, fills: &self.fill_names };
        if let Ok(fields) = fields(self.db, v)
            && let Some(taken) = self.library.take_opening(id, [width, height, z], thickness, measured(&p), &attributes)
        {
            item["flip_hand"] = json!(fields.byte(118)? != 0);
            let definition = self.library.definition(taken.definition);
            item["flip_facing"] = json!(library_facing(fields, host.reversed, definition)?);
            self.session.model_mut().project_layers.symbols.insert(native_guid(id), library_symbol(definition, pen));
            let part = library::main_guid(self.db.one(v, "part")?);
            let command = if window { "window" } else { "door" };
            self.objects.place(part, (taken.definition, definition), taken.values, (command, id, item));
            self.report.partial(id, "translated library opening");
            return Ok(());
        }
        let mut s = Shape { dims: dims.clone(), ..Shape::default() };
        if is_niche(&p) {
            item["flip_facing"] = json!((v.byte(size - 4)? == 0) ^ host.reversed);
        }
        // The cut-only door symbol uses its whole nominal opening. The window
        // or a niche may instead have a partial cut on this storey.
        let display = if !window && (p.get("gs_masonry_arch_int") == 5. || !p.panels.is_empty()) {
            Representation::Symbolic
        } else {
            Representation::Projected
        };
        self.session.model_mut().project_layers.symbols.insert(native_guid(id), PlanSymbol { display, pen, ..Default::default() });
        let result = if let Some(label) = opening_cut(&mut s, &p, height, width) {
            Ok(label)
        } else {
            let from_back = v.byte(size - 4)? == v.byte(size - 3)?;
            s.dims[if from_back { "BackReveal" } else { "Reveal" }] = json!(v.mm(at + 48)?);
            self.panels(&mut s, p, window, width, height)
        };
        let name = match result {
            Ok(label) => label,
            Err(_) => {
                self.objects.proxies += 1;
                s = Shape { dims, ..Shape::default() };
                s.block([L, R], ["0", "Height"], ["-Wall Thickness / 2", "Wall Thickness / 2"], "");
                format!("{} · Габарит", if window { "Окно" } else { "Дверь" })
            }
        };
        // Only the frame follows the seating depth. A shaped opening
        // cuts across the host even when the frame stands outside it.
        if s.dims.get("Depth").is_some() && s.dims.get(PANEL).is_some() {
            item["flip_facing"] = json!((v.byte(size - 4)? != 0) ^ host.reversed);
        }
        s.finish_panes(if window { PANEL } else { "Glazing" });
        s.source = part.ok().and_then(|part| library::main_guid(self.db.get(part)));
        self.report.partial(id, "reconstructed opening");
        self.objects.register(kind, &name, s, Some((id, item)));
        Ok(())
    }
    fn panels(&self, s: &mut Shape, mut p: Params, window: bool, width: f64, height: f64) -> Result<String> {
        let frame = p.first(&["ifc_liningthickness", "gs_frame_width"], 0.);
        let depth = p.first(&["ifc_liningdepth", "gs_frame_thk"], 0.);
        if !window && !p.panels.is_empty() && frame == 0. && p.get("glass_area_mm2") > 0. {
            let glass = p.first(&["gs_leaf_glass_mat", "gs_glass_mat"], 0.);
            let leaf = p.first(&["gs_leaf_thk", "gs_glass_thk"], 0.);
            require(leaf > 0. && depth >= leaf, "glass leaf dimensions")?;
            s.dims["Depth"] = json!(depth);
            s.dims[PANEL] = json!(self.finish(glass as usize)?);
            if let Ok(finish) = self.finish(p.get("gs_leaf_mat") as usize) {
                door::patch_fittings(s, &p, width, height, leaf, finish);
            }
            leaves(s, &p, frame, depth, None)?;
            return Ok(format!("Стеклянная дверь · {}", p.panels.len()));
        }
        require(
            !p.panels.is_empty() && frame > 0. && 2. * frame < width.min(height) && depth > 0. && depth <= width.max(height),
            "frame dimensions",
        )?;
        let mat = |p: &Params, keys: &[&str]| self.finish(p.first(keys, 0.) as usize);
        s.dims["Frame"] = json!(frame);
        s.dims["Depth"] = json!(depth);
        s.dims[FRAME] = json!(mat(&p, &["gs_frame_mat"])?);
        s.dims[PANEL] = json!(mat(&p, &[if window { "gs_glass_mat" } else { "gs_leaf_mat" }])?);
        let circle = window && p.get("gs_masonry_arch_int") == 7. && p.get("gs_res") > 0.;
        let spring = p.get(if window { "gs_shoulderheight" } else { "gs_shoulder_h" });
        let arch = p.get("gs_masonry_arch_int") == 5. && frame < spring && spring < height;
        let sliding = p.get("ms_slidingwidth") > 0.;
        if !window {
            if sliding && p.panels.len() == 1 && p.panels[0][1] == 0. && p.get("gs_leaf_panel_width") > 0. {
                let n = (p.get("ac_leaf_width") / p.get("gs_leaf_panel_width")).round() as usize;
                require((1..=8).contains(&n), "sliding leaf count")?;
                p.panels = vec![[p.get("gs_leaf_thk"), 1., 0., 0.]; n];
            }
            let t = p.get("ifc_transomoffset");
            if frame < t && t < height - 2. * frame {
                s.dims["TransomHeight"] = json!(height - t);
            }
            let glazed = p.get("glass_area_mm2") > 0.;
            if (glazed || !s.dims["TransomHeight"].is_null() || arch)
                && let Ok(glass) = mat(&p, &["gs_leaf_glass_mat", "gs_glass_mat"])
            {
                s.dims["Glazing"] = json!(glass);
                s.dims["Glass"] = json!(p.first(&["gs_glass_thk"], 10.));
                if glazed && !arch {
                    s.dims["Rail"] = json!((width / (5. * p.panels.len() as f64)).min(height / 8.).min(95.));
                }
            }
        }
        if circle || arch {
            if window {
                s.dims["Glass"] = json!(p.first(&["gs_glass_thk"], 10.));
            }
            if arch {
                arch_rise(s, height, spring);
            }
            if window
                && arch
                && let Ok(finish) = mat(&p, &["gs_sash_mat", "gs_frame_mat"])
                && arch::build(s, &p, frame, depth, finish)
            {
                return Ok("Арочное окно".into());
            }
            if !window
                && arch
                && let Ok(finish) = mat(&p, &["gs_trim_out_mat"])
                && arched_door::build(s, &p, finish, [width, height, frame, depth])
            {
                return Ok("Арочная дверь с раскладкой".into());
            }
            require(window || !s.dims["Glazing"].is_null(), "arch infill")?;
            return Ok(curved(s, window, circle, arch && spring >= height - frame).into());
        }
        if window {
            if let (Ok(sash), Ok(grille)) = (mat(&p, &["gs_sash_mat", "gs_frame_mat"]), mat(&p, &["gs_grill_mat", "gs_sash_mat"]))
                && paired::build(s, &p, frame, depth, sash, grille).is_some()
            {
                return Ok("Окно с двойной рамой и фрамугой".into());
            }
            if let (Ok(sash), Ok(trim)) = (mat(&p, &["gs_sash_mat", "gs_frame_mat"]), mat(&p, &["gs_trim_out_mat", "gs_frame_mat"]))
                && trimmed::build(s, &p, frame, depth, sash, trim).is_some()
            {
                return Ok("Створчатое окно с наружным наличником".into());
            }
            if let (Ok(vertical), Ok(horizontal)) = (mat(&p, &["gs_vertmull_mat"]), mat(&p, &["gs_midrail_mat"]))
                && divided::build(s, &p, frame, depth, vertical, horizontal).is_some()
            {
                return Ok("Глухое окно с раскладкой".into());
            }
            return grid(s, &p, depth);
        }
        let rows = mat(&p, &["gs_leaf_grill_mat", "gs_leaf_mat"]).ok().and_then(|finish| door::glazing(s, &p, frame, finish));
        leaves(s, &p, frame, depth, rows)?;
        if let Ok(finish) = mat(&p, &["gs_handle_mat"]) {
            handle::add(s, &p, finish);
        }
        let lined = if let (Ok(outside), Ok(inside)) = (mat(&p, &["gs_trim_out_mat"]), mat(&p, &["gs_trim_in_mat"])) {
            door::casing(s, &p, outside, inside)
        } else {
            false
        };
        if !lined && p.get("ifc_casingthickness") > 0. && p.get("ifc_casingdepth") > 0. {
            s.dims["Casing"] = json!(p.get("ifc_casingthickness"));
            s.dims["Trim"] = json!(p.get("ifc_casingdepth"));
            let l = "-Width / 2 - Casing + Frame / 3";
            let r = "Width / 2 + Casing - Frame / 3";
            for y in [["Wall Thickness / 2", "Wall Thickness / 2 + Trim"], ["-Wall Thickness / 2 - Trim", "-Wall Thickness / 2"]] {
                s.block([l, &format!("{l} + Casing")], ["0", TOP], y, FRAME);
                s.block([&format!("{r} - Casing"), r], ["0", TOP], y, FRAME);
                s.block([l, r], [TOP, "Height + Casing - Frame / 3"], y, FRAME);
            }
        }
        Ok(if sliding { "Раздвижная дверь".into() } else { format!("Дверь · {}", p.panels.len()) })
    }
}

/// Whether the reveals an opening leaves in its wall are scheduled. A plain one reports them. Library niches and cut-only symbols
/// have no body or scheduled finishing surface.
fn measured(p: &Params) -> bool {
    !is_niche(p) && p.get("openingarchheight") <= 0.01 && p.has("gs_wcont_line_int")
}

fn is_niche(p: &Params) -> bool {
    p.has("gs_fill_niche") && p.get("dep") > 0.
}

/// A library opening without a frame is a cut, not an opaque panel.
/// Keep its rise relative to the head so edits to Width and Height
/// rebuild the cut in the hosted object's own XZ plane.
fn opening_cut(s: &mut Shape, p: &Params, height: f64, width: f64) -> Option<String> {
    let niche = is_niche(p);
    let no_frame = p.has("gs_frame_thk") && p.get("gs_frame_thk") == 0.;
    let empty = p.panels.is_empty()
        && p.has("gs_window_frame")
        && ["gs_window_frame", "gs_window_sash", "gs_door_frame", "gs_door_panel"].iter().all(|n| p.get(n) == 0.);
    if !niche && (!(no_frame || empty) || !p.has("ac_wallhole_width")) {
        return None;
    }
    let rise = p.get("openingarchheight");
    s.dims["Measure Reveals"] = json!(measured(p));
    let (name, profile) = if rise > 0.01 {
        s.dims["RatioRise"] = json!(rise.min(height) / height);
        ("Арочный проём", arch::opening(p, height, rise, width))
    } else {
        ("Прямоугольный проём", vec![json!([L, 0]), json!([R, 0]), json!([R, "Height"]), json!([L, "Height"])])
    };
    if niche {
        s.dims["Depth"] = json!(p.get("dep"));
    }
    let from = if niche { "Wall Thickness / 2 - Depth" } else { "-Wall Thickness / 2 - 1" };
    s.forms.push(json!({"void":true,"plane":"xz","profile":profile,
        "from":from,"to":"Wall Thickness / 2 + 1"}));
    Some(if niche { "Ниша" } else { name }.into())
}

// Keep the rise when the head moves. An absolute spring line can end up
// above a lowered head and invert the frame.
fn arch_rise(s: &mut Shape, height: f64, spring: f64) {
    s.dims["ArchRise"] = json!(height - spring);
    s.derive([("Shoulder", "length", "Height - ArchRise")]);
}

fn curved(s: &mut Shape, window: bool, circle: bool, shallow: bool) -> &'static str {
    let shoulder = if circle { "Height / 2" } else { "Shoulder" };
    let point = |i: usize, inner: bool| {
        let a = i as f64 * std::f64::consts::PI / 16.;
        let inset = if inner { " - Frame" } else { "" };
        let x = format!("{}(Width / 2{inset}) * {:.7}", if a.cos() < 0. { "-" } else { "" }, a.cos().abs());
        let z = if inner && shallow {
            format!("{shoulder} - Frame + (Height - {shoulder}) * {:.7}", a.sin().abs())
        } else {
            format!("{shoulder} {} (Height - {shoulder}{inset}) * {:.7}", if i <= 16 { "+" } else { "-" }, a.sin().abs())
        };
        json!([x, z])
    };
    let end = if circle { 32 } else { 16 };
    // The host keeps its own layers and finishes around the head. Cut
    // the outer rim itself instead of filling the corners of a rectangle
    // with an imitation wall inside the object.
    let mut profile: Vec<_> = (0..if circle { end } else { end + 1 }).map(|i| point(i, false)).collect();
    if !circle {
        profile.extend([json!([L, 0]), json!([R, 0])]);
    }
    s.forms.push(json!({"plane":"xz", "void":true, "cuts":"host", "profile":profile,
        "from":"-Wall Thickness / 2 - 1", "to":"Wall Thickness / 2 + 1"}));
    for start in (0..end).step_by(8) {
        let range = start..=start + 8;
        let mut rim: Vec<_> = range.clone().map(|i| point(i, false)).collect();
        rim.extend(range.rev().map(|i| point(i, true)));
        s.forms.push(json!({"plane":"xz","profile":rim,"from":BACK,"to":FACE,"material":FRAME}));
    }
    let mut glass: Vec<_> = (0..if circle { 32 } else { 17 }).map(|i| point(i, true)).collect();
    if !circle {
        let bottom = if window { "Frame" } else { "0" };
        for x in [[L, A], [B, R]] {
            s.block(x, [bottom, shoulder], DEPTH, FRAME);
        }
        if window {
            s.block([L, R], ["0", "Frame"], DEPTH, FRAME);
        }
        glass.extend([json!([A, bottom]), json!([B, bottom])]);
    }
    s.forms.push(json!({"plane":"xz","profile":glass,"from":GLASS[0],"to":GLASS[1],"material":if window{PANEL}else{"Glazing"}}));
    if !window {
        s.block(["-Frame / 2", "Frame / 2"], ["0", TOP], DEPTH, PANEL);
        s.block([A, B], ["0", "Frame * 2"], DEPTH, PANEL);
    }
    if circle {
        "Круглое окно"
    } else if window {
        "Арочное окно"
    } else {
        "Арочная дверь"
    }
}

#[test]
fn curved_frame_cut_follows_both_sizes_and_leaves_the_wall_above_its_corners() {
    for (window, circle, shallow) in [(true, true, false), (true, false, false), (true, false, true), (false, false, false)] {
        let mut shape = Shape {
            dims: json!({"Width":1200,"Height":1200,"Frame":60,"Depth":90,"Reveal":20,
                "Glass":8,"FrameFinish":"","PanelFinish":""}),
            ..Default::default()
        };
        if !circle {
            arch_rise(&mut shape, 1200., if shallow { 1160. } else { 750. });
        }
        if window {
            shape.dims["Sill Height"] = json!(400);
        } else {
            shape.dims["Glazing"] = json!("");
        }
        curved(&mut shape, window, circle, shallow);
        let mut objects = ObjectDefinitions::default();
        objects.register(if window { "window" } else { "door" }, "Crown", shape, None);
        let mut session = Session::new();
        objects.install(&mut session, &Progress::new(), &mut Compatibility::default()).unwrap();
        let def = &session.model.objects["Crown"];
        for (width, height, wall) in [(1200., 1200., 240.), (1400., 1200., 280.), (1200., 1215., 420.), (1200., 1020., 240.)] {
            let input = BTreeMap::from([("Width".to_owned(), json!(width)), ("Height".to_owned(), json!(height))]);
            let values = def.values_in("Standard", &input, wall).unwrap();
            let voids = def.host_voids(&values).unwrap();
            assert_eq!(voids.len(), 1);
            let mut corners = voids[0].iter().flatten();
            assert!(corners.clone().any(|p| p[0].abs() < 0.001 && (p[2] - height).abs() < 0.001 && p[1] > wall / 2.));
            assert!(corners.clone().any(|p| (p[0] - width / 2.).abs() < 0.001 && p[1] < -wall / 2.));
            assert!(corners.all(|p| p[2] < height - 0.001 || p[0].abs() < 0.001));
            assert_eq!(
                def.pieces(&values).unwrap().len(),
                if circle {
                    5
                } else if window {
                    6
                } else {
                    7
                }
            );
        }
    }
}

#[derive(Default)]
struct Grid {
    panes: Vec<[String; 2]>,
    bars: Vec<[String; 2]>,
}
fn spans(s: &mut Shape, p: &Params, vertical: bool) -> Result<Grid> {
    let (dim, bar, mut start, end) =
        if vertical { ("Width", "Mullion", A.to_string(), B) } else { ("Height", "Transom", "Frame".to_string(), TOP) };
    let width = if vertical { p.first(&["gs_mullion_w", "ifc_mullionthickness"], 0.) } else { p.get("ifc_transomthickness") };
    let size = s.dims[dim].as_f64().ok_or("missing dimension")?;
    let frame = s.dims["Frame"].as_f64().ok_or("missing frame")?;
    let mut previous = frame;
    let mut grid = Grid::default();
    for order in ["first", "second"] {
        let cut = p.get(&format!("ifc_{order}{}offset", bar.to_lowercase()));
        if cut == 0. {
            continue;
        }
        let centre = cut * size;
        require(width > 0. && previous < centre - width / 2. && centre + width / 2. < size - frame, "invalid grid")?;
        previous = centre + width / 2.;
        s.dims[bar] = json!(width);
        let key = format!("Ratio{dim}{}", grid.bars.len() + 1);
        s.dims[&key] = json!(cut);
        let line = format!("{}{dim} * {key}", if vertical { "-Width / 2 + " } else { "" });
        let lo = format!("{line} - {bar} / 2");
        let hi = format!("{line} + {bar} / 2");
        grid.panes.push([start, lo.clone()]);
        grid.bars.push([lo, hi.clone()]);
        start = hi;
    }
    grid.panes.push([start, end.into()]);
    Ok(grid)
}
fn frame_rails(s: &mut Shape, bottom: &str) {
    for edge in [[L, A], [B, R]] {
        s.block(edge, [bottom, TOP], DEPTH, FRAME);
    }
    s.block([L, R], ["0", bottom], DEPTH, FRAME);
    s.block([L, R], [TOP, "Height"], DEPTH, FRAME);
}

fn grid(s: &mut Shape, p: &Params, depth: f64) -> Result<String> {
    let x = spans(s, p, true)?;
    let z = spans(s, p, false)?;
    let (cols, rows) = (x.panes.len(), z.panes.len());
    let full = p.panels.iter().find(|r| r[3] == 1. || r[3] == 3.).map(|r| if r[3] == 1. { 0 } else { 1 });
    let split =
        p.panels.len() == 3 && cols == 2 && rows == 2 && full.is_some() && [4., 5.].iter().all(|n| p.panels.iter().any(|r| r[3] == *n));
    let glass = p.get("gs_glass_thk");
    require((split || p.panels.len() == cols * rows) && glass > 0. && glass <= depth, "window panels")?;
    s.dims["Glass"] = json!(glass);
    frame_rails(s, "Frame");
    for [a, b] in &x.bars {
        s.block([a, b], ["Frame", TOP], DEPTH, FRAME);
    }
    for (col, [a, b]) in x.panes.iter().enumerate() {
        if split && Some(col) == full {
            s.block([a, b], ["Frame", TOP], GLASS, PANEL);
            continue;
        }
        for [c, d] in &z.bars {
            s.block([a, b], [c, d], DEPTH, FRAME);
        }
        for (row, [c, d]) in z.panes.iter().enumerate() {
            if !split && p.get("gs_sash_width") > 0. && p.panels[col * rows + row][0] > 0. && p.panels[col * rows + row][1] > 0. {
                s.dims["Sash"] = json!(p.get("gs_sash_width"));
                let [l, r, lo, hi] = [format!("{a} + Sash"), format!("{b} - Sash"), format!("{c} + Sash"), format!("{d} - Sash")];
                let sash = ["FrameFace - Sash / 2", "FrameFace + Sash / 2"];
                s.block([a, &l], [&lo, &hi], sash, FRAME);
                s.block([&r, b], [&lo, &hi], sash, FRAME);
                s.block([a, b], [c, &lo], sash, FRAME);
                s.block([a, b], [&hi, d], sash, FRAME);
                s.block([&l, &r], [&lo, &hi], GLASS, PANEL);
            } else {
                s.block([a, b], [c, d], GLASS, PANEL);
            }
        }
    }
    Ok(if split { "Окно с боковой панелью".into() } else { format!("Окно {cols}×{rows}") })
}

fn leaves(s: &mut Shape, p: &Params, frame: f64, depth: f64, rows: Option<usize>) -> Result<()> {
    // The width can remain populated on a flat frame or a separate stop.
    let style = p.get("gs_frame_style_m");
    let rebate = if style == 1. || style == 2. { 0. } else { p.get("gs_rebate_width") };
    let leaf = if p.panels[0][0] == 0. { p.first(&["gs_leaf_thk", "gs_glass_thk"], 0.) } else { p.panels[0][0] };
    require(
        (rebate == 0. || rebate < frame)
            && leaf > 0.
            && leaf <= depth
            && p.panels.iter().all(|r| r[1] > 0. && (r[0] == 0. || r[0] == leaf)),
        "leaf dimensions",
    )?;
    s.dims["Leaf"] = json!(leaf);
    let (jamb, mut head) = if rebate > 0. {
        s.dims["Rebate"] = json!(rebate);
        ("(Frame - Rebate)", "Height - Frame + Rebate")
    } else {
        ("Frame", if frame == 0. { "Height" } else { TOP })
    };
    let joint = "FrameFace - Depth + Leaf";
    let divided_head = transom::configure(s, p, frame, leaf, rebate);
    if divided_head {
        head = "Height - TransomHeight + Rebate";
    }
    if frame > 0. {
        // A jamb has one stepped section. Splitting it at the leaf plane
        // creates two extra faces along the entire height in the takeoff.
        if !door::splayed(s, p, frame) {
            door::frame(s, [L, R], [A, B], "Height", TOP, DEPTH);
        }
        // A separate stop may project beyond the frame into the reveal.
        if (style == 2. || (style == 0. && p.get("gs_ds") == 1.)) && p.get("gs_ds_thk") > 0. && p.get("gs_ds_w") > 0. {
            s.dims["StopDepth"] = json!(p.get("gs_ds_thk"));
            s.dims["Stop"] = json!(p.get("gs_ds_w"));
            door::frame(
                s,
                [A, B],
                ["-Width / 2 + Frame + Stop", "Width / 2 - Frame - Stop"],
                TOP,
                "Height - Frame - Stop",
                [joint, "FrameFace - Depth + Leaf + StopDepth"],
            );
        } else if rebate > 0. {
            let left = "-Width / 2 + Frame - Rebate";
            let right = "Width / 2 - Frame + Rebate";
            // Stop at the seat. The wall opening and subsequent leaves
            // must not be affected by this local cut.
            s.forms.push(json!({"plane":"xz","void":true,"cuts":"forms",
                "profile":[[left,"-1"],[right,"-1"],[right,head],[left,head]],
                "from":"FrameFace - Depth - 1","to":joint}));
        }
    }
    if !divided_head && !s.dims["TransomHeight"].is_null() {
        require(!s.dims["Glazing"].is_null(), "transom glazing")?;
        head = "Height - TransomHeight";
        let base = "Height - TransomHeight + Frame";
        s.block([A, B], [head, base], DEPTH, FRAME);
        s.block([A, B], [base, TOP], [BACK, "FrameFace - Depth + Glass"], "Glazing");
    }
    let total: f64 = p.panels.iter().map(|r| r[1]).sum();
    let panelled = panelled::configure(s, p, frame, leaf);
    let mut cumulative = 0.;
    let start = if frame == 0. { L.to_string() } else { format!("{L} + {jamb}") };
    let mut x = start.clone();
    for (i, r) in p.panels.iter().enumerate() {
        cumulative += r[1];
        let end = if i + 1 == p.panels.len() {
            if frame == 0. { R.to_string() } else { format!("{R} - {jamb}") }
        } else {
            let key = format!("RatioLeaf{}", i + 1);
            s.dims[&key] = json!(cumulative / total);
            if frame == 0. { format!("{start} + Width * {key}") } else { format!("{start} + (Width - 2 * {jamb}) * {key}") }
        };
        let panel_start = s.forms.len();
        let y = [BACK, joint];
        let fittings = s.dims.get("PatchFinish").is_some();
        if fittings {
            door::glass_leaf(s, [&x, &end], r[3] == 3.);
        } else if divided_head {
            transom::leaf(s, [&x, &end], head, y);
        } else if panelled {
            panelled::build(s, [&x, &end], head, y);
        } else if let Some(rows) = rows {
            door::lights(s, [&x, &end], head, y, rows);
        } else if s.dims["Rail"].is_null() {
            s.block([&x, &end], ["0", head], y, PANEL);
        } else {
            let (a, b, t) = (format!("{x} + Rail"), format!("{end} - Rail"), format!("{head} - Rail"));
            s.block([&x, &a], ["0", head], y, PANEL);
            s.block([&b, &end], ["0", head], y, PANEL);
            s.block([&a, &b], ["0", "Rail * 1.5"], y, PANEL);
            s.block([&a, &b], [&t, head], y, PANEL);
            s.block(
                [&a, &b],
                ["Rail * 1.5", &t],
                ["FrameFace - Depth + Leaf / 2 - Glass / 2", "FrameFace - Depth + Leaf / 2 + Glass / 2"],
                "Glazing",
            );
        }
        if r[2] == 1. && [1., 2., 3.].contains(&r[3]) {
            // A swinging leaf is shown open in plan. Keep its closed model
            // geometry for elevations and the 3D window.
            for form in &mut s.forms[panel_start..] {
                form["visibility"] = json!({"plan":false});
            }
            // The closed leaf overlaps the rebate. Its swing is dimensioned
            // from the reveal of the full jamb, along the clear opening.
            let clear = |v: &str| v.replace("(Frame - Rebate)", "Frame");
            let (x0, x1) = (clear(&x), clear(&end));
            let (hinge, from, to) = if r[3] == 3. { (&x1, 180, 270) } else { (&x0, -90, 0) };
            let radius = format!("({x1}) - ({x0})");
            // The plan swing starts at the back of the lining. Only
            // the closed model is centred on the glazing seat.
            let axis = BACK;
            s.symbols.push(json!({"line":[[hinge,axis],[hinge,format!("{axis} - ({radius})")]],"subcategory":"Opening"}));
            s.symbols.push(json!({"arc":{"centre":[hinge,axis],"radius":radius,"from":from,"to":to},"subcategory":"Opening"}));
        }
        x = end;
    }
    Ok(())
}
