//! IFC4 export (ISO 16739 as an ISO 10303-21 STEP file), the open BIM exchange format every BIM
//! tool reads. Levels become building storeys; walls (their plan outline, mitred where they join,
//! curved or straight), slabs, ceilings (coverings), spaces and columns get swept-solid bodies,
//! roofs, sloped slabs and walls attached to them closed shells of flat faces; each door and window
//! fills an opening element that voids its wall, so readers cut the hole, and a shaft voids each
//! slab, ceiling and roof it passes through with one; compound walls carry their layers as a
//! material layer set. A stair or a ramp is the sum of its parts: its flights, its landings and
//! the railings along it; a railing carries its rail's top line as its axis. What an element holds
//! of the project's parameters, and of its phase and design option, goes in property sets of its own;
//! the project's phases and design option sets in one on the project.

use crate::geom;
use crate::geom::P2;
use crate::model::Element;
use crate::model::Function;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Layer;
use crate::model::Model;
use crate::model::Operation;
use crate::model::ParameterKind;
use crate::model::Railing;
use crate::model::RoomArea;
use crate::model::heading;
use crate::model::mix;
use crate::object::ConnectorKind;
use crate::phasing;
use crate::quantities;
use crate::stairs;
use crate::view3d::P3;
use crate::walls;
pub use openarchistudio_drawing::ifc::*;
use openarchistudio_i18n::ui_msg;
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::fmt::Write;

mod solids;
use solids::Shape;
pub mod v2x3;

// What a GlobalId is for, so each one stays the same from export to export.
const PROJECT: u64 = 1;

const SITE: u64 = 2;

const BUILDING: u64 = 3;

const STOREY: u64 = 4;

const ELEMENT: u64 = 5;

const OPENING: u64 = 6;

const VOIDS: u64 = 7;

const FILLS: u64 = 8;

const AGGREGATES: u64 = 9;

const CONTAINS: u64 = 10;

const SPACES: u64 = 11;

const MATERIALS: u64 = 12;

const SHAFT: u64 = 13;

const SHAFT_VOIDS: u64 = 14;

const FLIGHT: u64 = 15;

const LANDING: u64 = 16;

const PARTS: u64 = 17;

const SLAB_MATERIALS: u64 = 18;

const COMPONENT_MATERIALS: u64 = 19;

const PROPERTIES: u64 = 20;

const DEFINES: u64 = 21;

const PHASED: u64 = 22;

const PHASED_DEFINES: u64 = 23;

const RUN_MATERIALS: u64 = 40;

const RUN_PROPERTIES: u64 = 41;

const RUN_DEFINES: u64 = 42;

const COMMON: u64 = 43;

const COMMON_DEFINES: u64 = 44;

const SYSTEMS: u64 = 45;

const SYSTEM_MEMBERS: u64 = 46;

const LOFTED: u64 = 47;

const LOFTED_DEFINES: u64 = 48;

const QUANTITIES: u64 = 49;

const QUANTITY_DEFINES: u64 = 50;

const TYPES: u64 = 51;

const TYPE_DEFINES: u64 = 52;

const DEVICE: u64 = 53;

const DEVICE_DEFINES: u64 = 54;

const CONNECTOR: u64 = 55;

const CONNECTOR_DEFINES: u64 = 56;

const TYPE_MATERIALS: u64 = 57;

const USAGE_MATERIALS: u64 = 58;

const CLASSIFIES: u64 = 59;

const REFERENCED: u64 = 60;

const WALLED: u64 = 61;

const WALLED_DEFINES: u64 = 62;

const FACE_OPENING: u64 = 63;

const FACE_VOIDS: u64 = 64;

const CIRCUIT_PARTS: u64 = 65;

const CIRCUIT_PROPERTIES: u64 = 66;

const CIRCUIT_DEFINES: u64 = 67;

const BREAKER: u64 = 68;

const BREAKER_PROPERTIES: u64 = 69;

const BREAKER_DEFINES: u64 = 70;

const DISTRIBUTION: u64 = 71;

const DISTRIBUTION_MEMBERS: u64 = 72;

const GRID: u64 = 73;

const GRID_CONTAINS: u64 = 74;

const PLOT_PROPERTIES: u64 = 75;

const PLOT_DEFINES: u64 = 76;

const PLOT_NAMES: u64 = 77;

const PLOT_NAMES_DEFINES: u64 = 78;

const PANEL_PROPERTIES: u64 = 79;

const PANEL_DEFINES: u64 = 80;

const DISTRIBUTION_SERVES: u64 = 81;

const CIRCUIT_MEMBERS: u64 = 82;

const CLASSIFIED: u64 = 83;

const INFO: u64 = 84;

const INFO_DEFINES: u64 = 85;

const MAP: u64 = 86;

const MAP_DEFINES: u64 = 87;

const CRS: u64 = 88;

const CRS_DEFINES: u64 = 89;

const STAIR_COVERS: u64 = 90;

const STAIR_MEMBERS: u64 = 91;

const FLIGHT_PSET: u64 = 94;

const FLIGHT_PSET_DEFINES: u64 = 95;

const STAIR_OWN: u64 = 96;

const STAIR_OWN_DEFINES: u64 = 97;

const STAIR_MATERIALS: u64 = 98;

const CURTAIN_PART: u64 = 99;

const CURTAIN_MATERIALS: u64 = 100;

/// The project's classification tables' codes (`classify`).
const CODES_CLASSIFIED: u64 = 101;

/// A framed wall's, floor's or roof's members, and their material.
const FRAMING_MEMBER: u64 = 102;

const FRAMING_MATERIALS: u64 = 103;

/// A railing's parts, each a product of its own; the railing made of them; and each one's material.
const RAILING_PART: u64 = 104;

const RAILING_PARTS: u64 = 105;

const RAILING_PART_MATERIALS: u64 = 106;

/// Site footprint metadata in curve order: Names, Guids and Levels (native GUIDs).
pub const PROPERTY_LINES: &str = "OpenArchiStudio_PropertyLines";

/// The set an element's `Pset_ElectricalDeviceCommon`'s values go in, of a device's power connector.
const DEVICE_SET: &str = "Pset_ElectricalDeviceCommon";

/// Whether the export writes property `name` of set `set` itself, from what an element is: its `LoadBearing` and `Status` in
/// its `Pset_*Common`, a device's poles, power factor and voltage. A value of a parameter of that name there is the export's.
pub fn own_property(set: &str, name: &str) -> bool {
    let common = set.starts_with("Pset_") && set.ends_with("Common");
    (common && matches!(name, "LoadBearing" | "Status"))
        || (set == DEVICE_SET && matches!(name, "NumberOfPoles" | "PowerFactor" | "RatedVoltage"))
        || stair_property(set, name)
}

/// Whether property `name` of set `set` is one the export works out of a stair itself, in its common set and its flights':
/// what the stair is (its risers, its going, its headroom), never a parameter of it, so an import leaves it out.
pub fn stair_property(set: &str, name: &str) -> bool {
    matches!(set, "Pset_StairCommon" | "Pset_StairFlightCommon")
        && matches!(
            name,
            "NumberOfRiser"
                | "NumberOfTreads"
                | "RiserHeight"
                | "TreadLength"
                | "NosingLength"
                | "WalkingLineOffset"
                | "RequiredHeadroom"
                | "Headroom"
                | "WaistThickness"
                | "IsExternal"
        )
}

/// A number for `text`, the same each time: what keys a GlobalId made for a name.
fn key_of(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// The property set a run's justification and category go in (its system is an IfcSystem it is assigned to).
pub const RUN: &str = "OpenArchiStudio_Run";

/// OpenArchiStudio's own property set on a stair: the stair as OpenArchiStudio holds it (its path, spiral, sketch, winders, landings),
/// and its type, so an import makes it a stair again rather than measuring its solids.
pub const STAIR: &str = "OpenArchiStudio_Stair";

/// The property set a distribution board's data goes in: `Mains` (amperes), `Slots`, `DistributionSystem` (its name) and `SupplyFrom`
/// (the GlobalId of the board that supplies it). The system is also an IfcDistributionSystem the board is assigned to, which is
/// what another tool reads it from.
pub const PANEL: &str = "OpenArchiStudio_Panel";

/// The property set a circuit's own data goes in, on its `IfcDistributionCircuit`: `Number`, `Rating` (the breaker, amperes), `Poles`,
/// `Voltage` (the name, when it names one), `Classification`, `DemandFactor`, `Panel` (the GlobalId of its board, which is the
/// board's GUID) and `Wires` (JSON). Its devices are what is assigned to it, with its breaker, an `IfcProtectiveDevice`.
pub const CIRCUIT_SET: &str = "OpenArchiStudio_Circuit";

/// The property set a lofted mass records how its footprint and its top outline pair up in, corner for corner (the body is
/// a closed face set that doesn't say): `Loft`, JSON `{bottom, top}`.
pub const LOFT: &str = "OpenArchiStudio_Mass";

/// A wall's authored location line (`Location`), and the GlobalIds of the roof or floor its top and base follow
/// (`AttachTop`, `AttachBase`). Its Axis representation lies on that location line.
pub const WALL: &str = "OpenArchiStudio_Wall";

/// A lone grid axis cannot form an IfcGrid's two nonempty, disjoint axis sets. Its curve annotation carries this object
/// type so import can restore it as a native grid rather than inventing another axis.
pub const GRID_AXIS: &str = "OpenArchiStudio_GridAxis";

/// The property set what a placed device's connector says that IFC's `Pset_ElectricalDeviceCommon` has no property for goes
/// in: its load in VA (in all, and `LoadVAPhase1`… for each phase), its system and its classification.
pub const CONNECTOR_SET: &str = "OpenArchiStudio_Connector";

/// The property set on the project its information goes in, each field under the name Revit gives it
/// (`project_info::FIELDS`): what IFC's own attributes (the project's phase, the building's name and address) don't hold, and
/// those too, as typed, so they come back as they were.
pub const PROJECT_INFO: &str = "OpenArchiStudio_ProjectInformation";

/// The property set an element's phase and design option go in; on the project, its phases and design option sets.
pub const PHASING: &str = "OpenArchiStudio_Phasing";

/// What a `Phase Created` says of itself when the element holds none: it was made in the first phase.
pub const IMPLIED: &str = "Implied: no phase is set for it, so it was made in the first phase";

/// What a stair's or a ramp's IFC type is, by its landings: `kind` is STAIR or RAMP.
/// A stair's predefined type, as IFC4 names the shapes: from its landings, its path's turns, or its spiral.
fn stair_shape(st: &crate::model::Stair) -> String {
    if st.spiral.is_some() {
        return ".SPIRAL_STAIR.".into();
    }
    if !st.path.is_empty() {
        if st.path.iter().any(|p| p.arc != 0.0) {
            return ".CURVED_RUN_STAIR.".into();
        }
        // The turns between its flights: those at both ends of a landing are one turn.
        let mut turns: Vec<f64> = Vec::new();
        let mut from = st.start;
        let mut way: Option<f64> = None;
        let mut pending = 0.0;
        for p in &st.path {
            let d = p.to - from;
            if d.length() < 1e-6 {
                continue;
            }
            let a = d.1.atan2(d.0).to_degrees();
            if let Some(w) = way {
                pending += (a - w + 540.0).rem_euclid(360.0) - 180.0;
            }
            if !p.landing {
                if pending.abs() > 1.0 {
                    turns.push(pending);
                }
                pending = 0.0;
            }
            way = Some(a);
            from = p.to;
        }
        if st.path.iter().any(|p| p.winders > 0) {
            return match turns.len() {
                1 => ".QUARTER_WINDING_STAIR.".into(),
                2 if turns.windows(2).all(|p| p.first().map(|t| t.signum()) == p.get(1).map(|t| t.signum())) => {
                    ".HALF_WINDING_STAIR.".into()
                }
                _ => ".NOTDEFINED.".into(),
            };
        }
        let turned: Vec<crate::model::Landing> =
            turns.iter().map(|t| crate::model::Landing { turn: (t / 90.0).round() * 90.0, ..Default::default() }).collect();
        let landings = st.path.iter().filter(|p| p.landing).count();
        if turned.is_empty() && landings > 0 {
            return ".TWO_STRAIGHT_RUN_STAIR.".into();
        }
        return shape_of(&turned, "STAIR");
    }
    if st.landings.iter().any(|l| l.winders > 0) {
        return match st.landings.len() {
            1 => ".QUARTER_WINDING_STAIR.".into(),
            2 => ".HALF_WINDING_STAIR.".into(),
            _ => ".NOTDEFINED.".into(),
        };
    }
    shape_of(&st.landings, "STAIR")
}

fn shape_of(landings: &[crate::model::Landing], kind: &str) -> String {
    let turns: Vec<f64> = landings.iter().map(|l| l.turn).collect();
    let shape = match turns.as_slice() {
        [] => "STRAIGHT_RUN",
        [0.0] => "TWO_STRAIGHT_RUN",
        [t] if t.abs() == 90.0 => "QUARTER_TURN",
        [t] if t.abs() == 180.0 => "HALF_TURN",
        [a, b] if a.abs() == 90.0 && a == b => "TWO_QUARTER_TURN",
        _ => return ".NOTDEFINED.".into(),
    };
    format!(".{shape}_{kind}.")
}

/// The codes elements and their types hold from the project's classification tables, as ISO 16739's classification resource
/// has them: an `IfcClassification` for each system (its publisher, edition and name), an `IfcClassificationReference` for
/// each code held (its code, title and system), and an `IfcRelAssociatesClassification` from each code to the elements
/// that hold it, theirs or their type's. What it wrote, each product's parameters (the code's and its title's), which the
/// export then writes neither as properties nor as references of the parameter's own classification.
fn classify<'m>(w: &mut Step, m: &'m Model, products: &BTreeMap<Id, u64>) -> BTreeSet<(&'m str, u64)> {
    use crate::classification::{self as cls, Target};
    let mut codes: BTreeMap<(String, String), (u64, Vec<u64>)> = BTreeMap::new();
    let mut written = BTreeSet::new();
    for b in &m.classification.bindings {
        let (Some(table), Some(q)) = (m.classification.tables.get(&b.table), m.parameters.get(&b.parameter)) else { continue };
        let def = cls::system(&table.system);
        // One classification a system: Uniclass's Ss and Pr are both Uniclass 2015.
        let name = def.map_or_else(|| b.table.clone(), |d| d.name.to_string());
        for (&id, &ent) in products {
            let Some(e) = m.elements.get(id) else { continue };
            if !q.categories.iter().any(|c| c == e.category()) {
                continue;
            }
            let Some(item) = cls::current(m, b, &Target::Element(id)).and_then(|c| table.find(c)) else { continue };
            // One for each system, shared with an object's OmniClass and a parameter's own classification; one edition for
            // it, or none when its tables disagree: NBR 15965's parts came out years apart.
            let mut editions = m
                .classification
                .tables
                .values()
                .filter(|t| if def.is_some() { t.system == table.system } else { std::ptr::eq(*t, table) })
                .map(|t| t.edition.as_str());
            let first = editions.next().unwrap_or_default();
            let edition = (!first.is_empty() && editions.all(|e| e == first)).then_some(first);
            let system = w.classification_by(&name, def.map(|d| d.publisher), edition);
            let entry = codes.entry((name.clone(), item.code.clone())).or_insert_with(|| {
                let r = w.add(format!("IFCCLASSIFICATIONREFERENCE($,{},{},#{system},$,$)", s(&item.code), s(&item.title)));
                (r, Vec::new())
            });
            if !entry.1.contains(&ent) {
                entry.1.push(ent);
            }
            written.insert((b.parameter.as_str(), ent));
            if let Some(title) = &b.title {
                written.insert((title.as_str(), ent));
            }
        }
    }
    for ((name, code), (r, ents)) in codes {
        let key = name
            .bytes()
            .chain([0])
            .chain(code.bytes())
            .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        w.add(format!("IFCRELASSOCIATESCLASSIFICATION({},$,$,$,({}),#{r})", w.guid(CODES_CLASSIFIED, key), refs(&ents)));
    }
    written
}

/// A STEP string literal: `'` doubled, `\` doubled, anything outside printable ASCII as `\X2\…\X0\`
/// (UCS-2), or past it as `\X4\…\X0\` (UCS-4).
pub fn s(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        match c {
            '\'' => out.push_str("''"),
            '\\' => out.push_str(r"\\"),
            ' '..='~' => out.push(c),
            _ if u32::from(c) > 0xFFFF => {
                let _ = write!(out, r"\X4\{:08X}\X0\", u32::from(c));
            }
            _ => {
                let _ = write!(out, r"\X2\{:04X}\X0\", u32::from(c));
            }
        }
    }
    out.push('\'');
    out
}

/// A STEP real: always with a decimal point.
pub fn real(x: f64) -> String {
    let x = if x.is_finite() && x != 0.0 { x } else { 0.0 };
    format!("{x:.6}").trim_end_matches('0').to_string()
}

/// A direction's ratio: as a real, to twelve places, so a turn reads back to the millionth of a degree.
pub fn ratio(x: f64) -> String {
    let x = if x.is_finite() && x != 0.0 { x } else { 0.0 };
    format!("{x:.12}").trim_end_matches('0').to_string()
}

/// A curtain wall: no body of its own, the sum of its mullions (`IfcMember`) and panels (`IfcPlate`), placed from it. Parts of
/// the same shape share one `IfcProductDefinitionShape`, so identical parts are written once. A part's GlobalId is made from
/// the wall's GUID and its address on the pattern, so it stays through every export while the wall does. Returns the wall.
fn curtain_wall(w: &mut Step, m: &Model, id: Id, wl: &crate::model::Wall, storey: u64) -> u64 {
    use crate::curtain::{self, PartKind};
    let u = wl.axis().tangent(0.0);
    let at = w.place(Some(storey), (wl.start.0, wl.start.1, wl.base_offset), Some(u));
    let shape = w.finished(m, id, at, &[], None);
    let body = shape.unwrap_or_default();
    let ent = w.add(format!(
        "IFCCURTAINWALL({},$,{},$,{},#{at},{body},'{id}',.NOTDEFINED.)",
        w.guid(ELEMENT, id),
        s(&wl.type_name),
        s(&wl.type_name)
    ));
    w.typed("IFCCURTAINWALLTYPE", ".NOTDEFINED.", &wl.type_name, ent);
    if shape.is_some() {
        return ent;
    }
    let l = curtain::layout(m, wl);
    let plane = curtain::grid_plane(m, wl);
    let mut shapes: Vec<Option<u64>> = vec![None; l.shapes.len()];
    let mut parts = Vec::with_capacity(l.parts.len());
    let mut by_material: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let guid_of_wall = w.own.get(&id).map_or(u128::from(id), |g| g.as_u128());
    // A place a shaped wall's region cuts in two has a part for each piece, each its own GlobalId.
    let mut seen: HashMap<crate::curtain::Address, u32> = HashMap::new();
    for p in &l.parts {
        let Some(shape) = l.shapes.get(p.shape as usize) else { continue };
        let material = shape.material_in(m).unwrap_or_default().to_string();
        let body = match shapes.get(p.shape as usize).copied().flatten() {
            Some(body) => body,
            None => {
                let [da, dz, dc] = shape.size.map(|x| x / 2.0);
                let style = (!material.is_empty()).then(|| w.material_style(m, &material).1).flatten();
                let body = if shape.is_cut() {
                    let set = w.faceset(&shape.tris());
                    if let Some(style) = style {
                        w.add(format!("IFCSTYLEDITEM(#{set},(#{style}),$)"));
                    }
                    w.tessellated(&[set])
                } else {
                    let profile = w.profile(&[P2(-da, -dc), P2(da, -dc), P2(da, dc), P2(-da, dc)], &[]);
                    w.bodies(&[(profile, -dz, shape.size[1])], &[], style)
                };
                if let Some(x) = shapes.get_mut(p.shape as usize) {
                    *x = Some(body);
                }
                body
            }
        };
        let [along, up, across] = p.centre;
        let f = &l.surface;
        let place = if f.leans() || f.faceted() {
            // On a curved wall's chord, or tilted up a slanted wall's face: its axes in the wall's own frame.
            let (o, ax) = (f.at(along, up, across), f.axes(along, p.turn));
            let local = |v: [f64; 3]| [v[0] * u.0 + v[1] * u.1, -v[0] * u.1 + v[1] * u.0, v[2]];
            let d = local([o[0] - wl.start.0, o[1] - wl.start.1, o[2] - m.own_base(wl)]);
            w.place_tilted(at, (d[0], d[1], d[2]), local(ax[2]), local(ax[0]))
        } else {
            let turned = (p.turn != 0.0).then(|| P2(p.turn.cos(), p.turn.sin()));
            w.place(Some(at), (along, plane + across, up), turned)
        };
        let piece = seen.entry(p.address).and_modify(|n| *n += 1).or_insert(0);
        let global = s(&part_global(w.uid, guid_of_wall, p.address, *piece));
        let name = s(&shape.type_name);
        let part = match shape.kind {
            PartKind::Panel => {
                let part = w.add(format!("IFCPLATE({global},$,{name},$,{name},#{place},#{body},$,.CURTAIN_PANEL.)"));
                w.typed("IFCPLATETYPE", ".CURTAIN_PANEL.", &shape.type_name, part);
                part
            }
            PartKind::Mullion => {
                let part = w.add(format!("IFCMEMBER({global},$,{name},$,{name},#{place},#{body},$,.MULLION.)"));
                w.typed("IFCMEMBERTYPE", ".MULLION.", &shape.type_name, part);
                part
            }
        };
        parts.push(part);
        if !material.is_empty() {
            by_material.entry(material).or_default().push(part);
        }
    }
    for (i, (name, parts)) in by_material.iter().enumerate() {
        let material = w.material(m, name);
        w.add(format!(
            "IFCRELASSOCIATESMATERIAL({},$,$,$,({}),#{material})",
            s(&guid(w.uid, CURTAIN_MATERIALS, w.part(id, i))),
            refs(parts)
        ));
    }
    if !parts.is_empty() {
        w.add(format!("IFCRELAGGREGATES({},$,$,$,#{ent},({}))", w.guid(PARTS, id), refs(&parts)));
    }
    ent
}

/// A curtain wall part's GlobalId, from a hash of the wall's GUID and the part's address (its kind, column and row), so it
/// lasts while both do. Each is hashed whole: two addresses share one only by a 64-bit hash's chance, never as numbers packed
/// into one's bits did.
fn part_global(uid: u64, wall: u128, address: crate::curtain::Address, piece: u32) -> String {
    use crate::curtain::Address;
    let (kind, column, row) = match address {
        Address::Cell { column, row } => (0, column, row),
        Address::Vertical { column, row } => (1, column, row),
        Address::Horizontal { column, row } => (2, column, row),
        Address::Corner { column, row } => (3, column, row),
        Address::VerticalGrid { column, row } => (4, column, row),
        Address::HorizontalGrid { column, row } => (5, column, row),
        Address::Edge { column, row } => (6, column, row),
    };
    // The first piece's is what a part whole always had.
    let more = if piece == 0 { String::new() } else { format!("/{piece}") };
    guid(uid, CURTAIN_PART, key_of(&format!("{wall:032x}/{kind}/{column}/{row}{more}")))
}

/// A 22-character IFC GlobalId, the same for the same model, role and element on every export.
fn guid(uid: u64, role: u64, id: u64) -> String {
    let hi = mix(uid ^ mix(role.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ id));
    let lo = mix(hi ^ id.rotate_left(17) ^ role);
    compress((u128::from(hi) << 64) | u128::from(lo))
}

/// 128 bits as an IFC GlobalId: 22 base-64 digits, the first carrying the top 2 bits. An element's GUID written so is its
/// GlobalId, as IfcOpenShell's `guid.compress` writes a UUID.
pub fn compress(v: u128) -> String {
    let digit = |shift: u32| char::from(DIGITS[((v >> shift) & 63) as usize]);
    std::iter::once(digit(126)).chain((0..21).rev().map(|i| digit(6 * i))).collect()
}

/// A GUID's 128 bits folded to 64, to seed what an element writes beside itself.
fn fold(g: Guid) -> u64 {
    let v = g.as_u128();
    (v >> 64) as u64 ^ v as u64
}

fn refs(ids: &[u64]) -> String {
    ids.iter().map(|i| format!("#{i}")).collect::<Vec<_>>().join(",")
}

enum MeshKind {
    Solid,
    Closed,
    Open,
}

struct Step {
    out: String,
    next: u64,
    uid: u64,
    /// Each element's GUID, by its id.
    own: BTreeMap<Id, Guid>,
    /// Shared: the origin placement, +Z, the model's context and its body subcontext.
    world: u64,
    z: u64,
    context: u64,
    body: u64,
    /// Product frames in model coordinates, only when exporting solid operations.
    frames: BTreeMap<u64, solids::Frame>,
    /// Each material written: it, and the surface style its colour shades with.
    materials: BTreeMap<String, (u64, Option<u64>)>,
    /// What goes in each element's `Pset_*Common`: its entity, the set's name and its properties, written once at the end.
    common: BTreeMap<Id, (u64, &'static str, Vec<u64>)>,
    /// The values of the project's parameters that go in a set of another name than its own, by entity and set: written in that
    /// set where the export writes one of the name for the entity, else in a set of their own at the end.
    sets: BTreeMap<(u64, String), (Id, Vec<u64>)>,
    /// The occurrences of each type object, by its key (see `TypeKey`). Written once at the end.
    typed: BTreeMap<TypeKey, TypeBuild>,
    /// The profile definition of each section written, shared by the material profile set of the type that has it and the bodies of
    /// its occurrences.
    sections: BTreeMap<Section, u64>,
    /// What each OmniClass number and title classifies: type objects, else occurrences with none. Written once at the end.
    classified: BTreeMap<(String, String), Vec<u64>>,
    /// The `IfcClassification` of each system by its name, written the first time an object or a parameter asks for it.
    systems: BTreeMap<String, u64>,
    /// The schema written.
    schema: Schema,
    /// IFC2x3's owner history, which every rooted entity there has; 0 in the others, which do without.
    owner: u64,
    /// IFC2x3's map conversion and its CRS, said before there's a project to hold them: each set's name, GlobalId roles and
    /// properties.
    mapped: Vec<(&'static str, (u64, u64), Vec<u64>)>,
}

/// The IFC schema a file is written in: IFC4 (ISO 16739-1:2018); IFC4.3 (ISO 16739-1:2024, `IFC4X3_ADD2`), which IFC4's
/// entities are written in as they are, but for the attributes 4.3 added (a point list's tags, a virtual element's type); or
/// IFC2x3 (ISO/PAS 16739:2005, TC1), for the programs that read nothing newer, which each entity is turned into as it is
/// written (`v2x3`). IFC4.3 also names a board's class anew (`Step::add`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Schema {
    #[default]
    #[serde(rename = "ifc4")]
    Ifc4,
    #[serde(rename = "ifc4x3")]
    Ifc4x3,
    #[serde(rename = "ifc2x3")]
    Ifc2x3,
}

impl Schema {
    /// Its name in a file's `FILE_SCHEMA`.
    pub fn name(self) -> &'static str {
        match self {
            Schema::Ifc4 => "IFC4",
            Schema::Ifc4x3 => "IFC4X3_ADD2",
            Schema::Ifc2x3 => "IFC2X3",
        }
    }

    /// What `Pset_ElectricalDeviceCommon` names a device's current and voltage: `RatedCurrent` and `RatedVoltage`, which IFC2x3
    /// names `NominalCurrent` and `NominalVoltage`.
    fn device_ratings(self) -> [&'static str; 2] {
        match self {
            Schema::Ifc2x3 => ["NominalCurrent", "NominalVoltage"],
            Schema::Ifc4 | Schema::Ifc4x3 => ["RatedCurrent", "RatedVoltage"],
        }
    }

    /// The view its file says it is of: IFC4's design transfer view, IFC2x3's coordination view.
    fn view(self) -> &'static str {
        match self {
            Schema::Ifc2x3 => "CoordinationView_V2.0",
            Schema::Ifc4 | Schema::Ifc4x3 => "DesignTransferView",
        }
    }
}

/// A member's section as its type gives it: `width` and `depth` in mm (a round section is `width` across, so its depth is
/// its width), kept as bits so a section can key a map.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Section {
    width: u64,
    depth: u64,
    round: bool,
    profile: Option<(crate::profiles::GeometryKey, String)>,
}

impl std::fmt::Debug for Section {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("Section");
        out.field("width", &self.width).field("depth", &self.depth).field("round", &self.round);
        if let Some(profile) = &self.profile {
            out.field("profile", profile);
        }
        out.finish()
    }
}

impl Section {
    fn new(width: f64, depth: f64, round: bool) -> Section {
        Section { width: width.to_bits(), depth: if round { width } else { depth }.to_bits(), round, profile: None }
    }

    fn with_profile(mut self, profile: Option<&crate::model::Profile>) -> Self {
        self.profile = profile.map(|p| (p.geometry_key(), p.name.clone()));
        self
    }

    fn width(&self) -> f64 {
        f64::from_bits(self.width)
    }

    fn depth(&self) -> f64 {
        f64::from_bits(self.depth)
    }
}

/// What a type object's material profile set holds: its section, and the name of its material (empty for none: a column's type
/// has no material).
type Member = (Section, String);

/// A type object's key: its IFC class, what comes ahead of and after its predefined type (each with its comma), its name and, for
/// a beam's, column's or footing's, its member (two types of one name and two sections are two type objects).
type TypeKey = (String, String, String, String, Option<Member>);

/// A type object as the export builds it: the predefined type its occurrences share, their ids, and which of them use its
/// material profile set by each cardinal point.
struct TypeBuild {
    predefined: String,
    occurrences: Vec<u64>,
    usages: BTreeMap<u8, Vec<u64>>,
    /// The OmniClass number and title its object has, which the type object is classified by.
    omniclass: Option<(String, String)>,
}

/// The cardinal point (IFC4's `IfcCardinalPointReference`) a beam is placed by: its `justify` line, the top (8), the middle (5)
/// or the bottom (2) of its section, which an upright one, with no top or bottom, has in the middle.
fn cardinal_point(justify: crate::model::Justify, upright: bool) -> u8 {
    use crate::model::Justify;
    match justify {
        _ if upright => 5,
        Justify::Top => 8,
        Justify::Centre => 5,
        Justify::Bottom => 2,
    }
}

impl Step {
    /// Writes `#n=ENTITY;` and returns n. `entity` is IFC4's; in IFC2x3 it is written as that has it (`v2x3::downgrade`),
    /// a styled item's styles in the assignment they go in there.
    fn add(&mut self, entity: impl AsRef<str>) -> u64 {
        let entity = entity.as_ref();
        // IFC4.3 deprecates IFC4's `IfcElectricDistributionBoard` and its type for `IfcDistributionBoard`, of the same attributes.
        if let Some(rest) = entity.strip_prefix("IFCELECTRICDISTRIBUTIONBOARD").filter(|_| self.schema == Schema::Ifc4x3) {
            return self.write(&format!("IFCDISTRIBUTIONBOARD{rest}"));
        }
        if self.schema != Schema::Ifc2x3 {
            return self.write(entity);
        }
        if let Some(("IFCSTYLEDITEM", [item, styles, name])) = v2x3::split(entity).as_ref().map(|(n, a)| (*n, a.as_slice())) {
            let assignment = self.write(&format!("IFCPRESENTATIONSTYLEASSIGNMENT({styles})"));
            return self.write(&format!("IFCSTYLEDITEM({item},(#{assignment}),{name})"));
        }
        let entity = v2x3::downgrade(entity, self.owner);
        self.write(&entity)
    }

    /// Writes `#n=ENTITY;` as it is and returns n.
    fn write(&mut self, entity: &str) -> u64 {
        self.next += 1;
        let _ = writeln!(self.out, "#{}={};", self.next, entity);
        self.next
    }

    /// Where the file's coordinates lie on a map: the projected CRS (its name, description, geodetic datum, vertical datum,
    /// projection and zone, in `unit`) and the conversion of the context `ctx` to it (eastings, northings, height, the x
    /// axis's abscissa and ordinate, scale). IFC2x3 has neither entity, so there they are the project's `ePSet_ProjectedCRS`
    /// and `ePSet_MapConversion`, as buildingSMART's guide to georeferencing has them, with the same values; `project` is
    /// none while it isn't written yet.
    /// The map conversion: `conversion` its eastings, northings, height and x axis, `(unit, grid)` its scale, the file's unit to
    /// the map's and the ground-to-grid factor.
    fn map_conversion(&mut self, ctx: u64, project: Option<u64>, crs: [String; 6], unit: u64, at: [String; 5], (k, grid): (f64, f64)) {
        // IFC4.3's Scale is the unit's alone and its factors the grid's, in plan only, so heights stay true (FactorZ 1); IFC4 has
        // one Scale for all three, which carries both.
        if self.schema == Schema::Ifc4x3 {
            let target = self.add(format!("IFCPROJECTEDCRS({},#{unit})", crs.join(",")));
            let g = ratio(grid);
            self.add(format!("IFCMAPCONVERSIONSCALED(#{ctx},#{target},{},{},{g},{g},1.)", at.join(","), ratio(k)));
            return;
        }
        let [e, n, h, xa, xo] = at;
        let conversion = [e, n, h, xa, xo, ratio(k * grid)];
        if self.schema != Schema::Ifc2x3 {
            let target = self.add(format!("IFCPROJECTEDCRS({},#{unit})", crs.join(",")));
            self.add(format!("IFCMAPCONVERSION(#{ctx},#{target},{})", conversion.join(",")));
            return;
        }
        let named = |w: &mut Step, names: [(&str, &str); 6], values: [String; 6]| -> Vec<u64> {
            names
                .iter()
                .zip(values)
                .filter(|(_, v)| v != "$")
                .map(|((name, kind), v)| w.add(format!("IFCPROPERTYSINGLEVALUE('{name}',$,{kind}({v}),$)")))
                .collect()
        };
        let crs_names = [
            ("Name", "IFCLABEL"),
            ("Description", "IFCTEXT"),
            ("GeodeticDatum", "IFCIDENTIFIER"),
            ("VerticalDatum", "IFCIDENTIFIER"),
            ("MapProjection", "IFCIDENTIFIER"),
            ("MapZone", "IFCIDENTIFIER"),
        ];
        let conversion_names = [
            ("Eastings", "IFCLENGTHMEASURE"),
            ("Northings", "IFCLENGTHMEASURE"),
            ("OrthogonalHeight", "IFCLENGTHMEASURE"),
            ("XAxisAbscissa", "IFCREAL"),
            ("XAxisOrdinate", "IFCREAL"),
            ("Scale", "IFCREAL"),
        ];
        let crs = named(self, crs_names, crs);
        let conversion = named(self, conversion_names, conversion);
        self.mapped.push(("ePSet_ProjectedCRS", (CRS, CRS_DEFINES), crs));
        self.mapped.push(("ePSet_MapConversion", (MAP, MAP_DEFINES), conversion));
        if let Some(project) = project {
            self.map_sets(project);
        }
    }

    /// The sets `map_conversion` is holding for `project`, written on it.
    fn map_sets(&mut self, project: u64) {
        for (name, roles, props) in std::mem::take(&mut self.mapped) {
            self.define(project, name, &props, roles, 0);
        }
    }

    /// The GlobalId of what plays `role` for `id`: an element's or a storey's own is its GUID; what else an element writes
    /// (its openings, its parts, its relations) is made from its GUID too, so a new id changes none of them.
    fn guid(&self, role: u64, id: u64) -> String {
        match self.own.get(&id) {
            Some(g) if role == ELEMENT || role == STOREY => s(&compress(g.as_u128())),
            Some(g) => s(&guid(self.uid, role, fold(*g))),
            None => s(&guid(self.uid, role, id)),
        }
    }

    /// The GlobalId of the project, the site or the building (`role`): the one the file it was read from gave it, else its own.
    fn spatial(&self, role: u64, kept: Option<Guid>) -> String {
        kept.map_or_else(|| self.guid(role, 0), |g| s(&compress(g.as_u128())))
    }

    /// Part `i` of element `id`, for its GlobalId.
    fn part(&self, id: Id, i: usize) -> u64 {
        mix(self.own.get(&id).map_or(id, |g| fold(*g))).wrapping_add(i as u64)
    }

    /// A property of `kind` (an IFC measure or value type) whose value is `value` as STEP writes it.
    fn typed_property(&mut self, name: &str, kind: &str, value: &str) -> u64 {
        self.add(format!("IFCPROPERTYSINGLEVALUE({},$,{kind}({value}),$)", s(name)))
    }

    /// A text property, `note` describing it.
    fn text_property(&mut self, name: &str, note: Option<&str>, value: &str) -> u64 {
        let note = note.map_or_else(|| "$".to_string(), s);
        self.add(format!("IFCPROPERTYSINGLEVALUE({},{note},IFCTEXT({}),$)", s(name), s(value)))
    }

    /// A property set `name` of `props` for `ent`, and the project parameters' values that go in it; its GlobalIds from
    /// `(set, relation)` and `key`.
    fn define(&mut self, ent: u64, name: &str, props: &[u64], (set, relation): (u64, u64), key: u64) {
        let props = match self.sets.remove(&(ent, name.to_string())) {
            Some((_, more)) => [props, &more].concat(),
            None => props.to_vec(),
        };
        let set = self.add(format!("IFCPROPERTYSET({},$,{},$,({}))", self.guid(set, key), s(name), refs(&props)));
        self.add(format!("IFCRELDEFINESBYPROPERTIES({},$,$,$,(#{ent}),#{set})", self.guid(relation, key)));
    }

    /// Says `ent` is an occurrence of the type object `class` (with its `predefined` type) named `name`.
    fn typed(&mut self, class: &str, predefined: &str, name: &str, ent: u64) {
        self.typed_with(class, "", predefined, "", name, ent);
    }

    /// As `typed`, for a type with attributes beside its PredefinedType: `before` it and `after` it, each with its comma (a
    /// furniture type's assembly place comes before; a door's operation after). Occurrences whose predefined types differ make
    /// their type's NOTDEFINED: a roof type is flat only when every roof of it is. An empty `predefined` is a class that has none.
    fn typed_with(&mut self, class: &str, before: &str, predefined: &str, after: &str, name: &str, ent: u64) {
        let key = (class.to_string(), before.to_string(), after.to_string(), name.to_string(), None);
        self.build(key, predefined).occurrences.push(ent);
    }

    /// As `typed`, for a beam, a column or a footing: its type holds `member` (its section and material) as a material profile
    /// set, and `ent` uses that set, placed by `cardinal` (an `IfcCardinalPointReference`).
    fn typed_member(&mut self, class: &str, predefined: &str, name: &str, member: Member, cardinal: u8, ent: u64) {
        let key = (class.to_string(), String::new(), String::new(), name.to_string(), Some(member));
        let build = self.build(key, predefined);
        build.occurrences.push(ent);
        build.usages.entry(cardinal).or_default().push(ent);
    }

    /// The type object `key`'s build, new with `predefined`; occurrences whose predefined types differ make it NOTDEFINED.
    fn build(&mut self, key: TypeKey, predefined: &str) -> &mut TypeBuild {
        let build = self.typed.entry(key).or_insert_with(|| TypeBuild {
            predefined: predefined.to_string(),
            occurrences: Vec::new(),
            usages: BTreeMap::new(),
            omniclass: None,
        });
        if build.predefined != predefined {
            build.predefined = ".NOTDEFINED.".into();
        }
        build
    }

    /// Writes each type object once, with its `IfcRelDefinesByType` to its occurrences and, for a beam's, column's or footing's,
    /// its material profile set (one `IfcMaterialProfile`: its material and its section) with the `IfcMaterialProfileSetUsage`
    /// its occurrences use, one for each cardinal point. All the GlobalIds come from the class, the name and the member, so they
    /// are the same on every export.
    fn write_types(&mut self, m: &Model) {
        for ((class, before, after, name, member), TypeBuild { predefined, occurrences, usages, omniclass }) in
            std::mem::take(&mut self.typed)
        {
            let member_text = member.as_ref().map(|x| format!("{x:?}")).unwrap_or_default();
            let key = name
                .bytes()
                .chain(class.bytes())
                .chain(member_text.bytes())
                .fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3));
            // Six attributes after the name (description to element type), then `before`, the predefined type and `after`.
            let predefined = if predefined.is_empty() { predefined } else { format!(",{predefined}") };
            // IFC2x3 has no profile sets, and no type object for some classes (a roof's, a footing's): a member's material is
            // its occurrences' own there, and its section is in their bodies alone.
            if self.schema == Schema::Ifc2x3 {
                if v2x3::has_type(&class) {
                    let kind =
                        self.add(format!("{class}({},$,{},$,$,$,$,$,${before}{predefined}{after})", self.guid(TYPES, key), s(&name)));
                    self.add(format!("IFCRELDEFINESBYTYPE({},$,$,$,({}),#{kind})", self.guid(TYPE_DEFINES, key), refs(&occurrences)));
                }
                if let Some((_, material)) = member.filter(|(_, material)| !material.is_empty()) {
                    let material = self.material(m, &material);
                    self.add(format!(
                        "IFCRELASSOCIATESMATERIAL({},$,$,$,({}),#{material})",
                        self.guid(USAGE_MATERIALS, key),
                        refs(&occurrences)
                    ));
                }
                continue;
            }
            let kind = self.add(format!("{class}({},$,{},$,$,$,$,$,${before}{predefined}{after})", self.guid(TYPES, key), s(&name)));
            self.add(format!("IFCRELDEFINESBYTYPE({},$,$,$,({}),#{kind})", self.guid(TYPE_DEFINES, key), refs(&occurrences)));
            if let Some(o) = omniclass {
                self.classified.entry(o).or_default().push(kind);
            }
            let Some((section, material)) = member else { continue };
            let profile = self.section_profile(section);
            let material = if material.is_empty() { "$".to_string() } else { format!("#{}", self.material(m, &material)) };
            let entry = self.add(format!("IFCMATERIALPROFILE({},$,{material},#{profile},$,$)", s(&name)));
            let set = self.add(format!("IFCMATERIALPROFILESET({},$,(#{entry}),$)", s(&name)));
            self.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,(#{kind}),#{set})", self.guid(TYPE_MATERIALS, key)));
            for (cardinal, users) in usages {
                let usage = self.add(format!("IFCMATERIALPROFILESETUSAGE(#{set},{cardinal},$)"));
                let relation = self.guid(USAGE_MATERIALS, key.wrapping_add(u64::from(cardinal)));
                self.add(format!("IFCRELASSOCIATESMATERIAL({relation},$,$,$,({}),#{usage})", refs(&users)));
            }
        }
    }

    /// OmniClass, once, as the `IfcClassification` its references are of, and each number and title as an
    /// `IfcClassificationReference` associated with what it classifies. The GlobalIds follow the number and the title.
    fn write_classifications(&mut self) {
        let classified = std::mem::take(&mut self.classified);
        if classified.is_empty() {
            return;
        }
        let system = self.classification("OmniClass", None);
        for ((number, title), objects) in classified {
            let key = number
                .bytes()
                .chain([0])
                .chain(title.bytes())
                .fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3));
            let name = if title.is_empty() { "$".to_string() } else { s(&title) };
            let reference = self.add(format!("IFCCLASSIFICATIONREFERENCE($,{},{name},#{system},$,$)", s(&number)));
            self.add(format!("IFCRELASSOCIATESCLASSIFICATION({},$,$,$,({}),#{reference})", self.guid(CLASSIFIES, key), refs(&objects)));
        }
    }

    /// The `IfcClassification` named `system`, one for each name whichever writer asks first; `edition` is the first asker's.
    fn classification(&mut self, system: &str, edition: Option<&str>) -> u64 {
        self.classification_by(system, None, edition)
    }

    /// [`Step::classification`], with its publisher (`Source`) where the first asker knows it.
    fn classification_by(&mut self, system: &str, source: Option<&str>, edition: Option<&str>) -> u64 {
        if let Some(&written) = self.systems.get(system) {
            return written;
        }
        let source = source.map_or_else(|| "$".to_string(), s);
        let edition = edition.map_or_else(|| "$".to_string(), s);
        let written = self.add(format!("IFCCLASSIFICATION({source},{edition},$,{},$,$,$)", s(system)));
        self.systems.insert(system.to_string(), written);
        written
    }

    /// Quantity set `name` of `(name, kind, value)` for `ent`: kind `LENGTH` in mm, `AREA` in m², `VOLUME` in m³.
    fn quantities(&mut self, ent: u64, name: &str, values: &[(&str, &str, f64)], key: u64) {
        let qs: Vec<u64> = values.iter().map(|(n, kind, v)| self.add(format!("IFCQUANTITY{kind}({},$,$,{},$)", s(n), real(*v)))).collect();
        let set = self.add(format!("IFCELEMENTQUANTITY({},$,{},$,$,({}))", self.guid(QUANTITIES, key), s(name), refs(&qs)));
        self.add(format!("IFCRELDEFINESBYPROPERTIES({},$,$,$,(#{ent}),#{set})", self.guid(QUANTITY_DEFINES, key)));
    }

    /// A material by name, written once; one the library has, with its colour, for viewers to
    /// shade it in.
    fn material(&mut self, m: &Model, name: &str) -> u64 {
        self.material_style(m, name).0
    }

    /// A material by name, written once, and the surface style its colour shades with.
    fn material_style(&mut self, m: &Model, name: &str) -> (u64, Option<u64>) {
        if let Some(&written) = self.materials.get(name) {
            return written;
        }
        let id = self.add(format!("IFCMATERIAL({},$,$)", s(name)));
        let style = m.materials.get(name).map(|x| {
            // How see-through the material is, 0 for opaque to 1 for clear; none for an opaque one.
            let clear = if x.transparency == 0 { "$".to_string() } else { real(f64::from(x.transparency.min(100)) / 100.0) };
            let style = self.surface_style(&s(name), x.color, &clear);
            let item = self.add(format!("IFCSTYLEDITEM($,(#{style}),$)"));
            let rep = self.add(format!("IFCSTYLEDREPRESENTATION(#{},'Style','Material',(#{item}))", self.context));
            self.add(format!("IFCMATERIALDEFINITIONREPRESENTATION($,$,(#{rep}),#{id})"));
            style
        });
        self.materials.insert(name.to_string(), (id, style));
        (id, style)
    }

    /// A surface style named `name` (a STEP string, or `$` for none) that shades in `rgb`, `clear` how see-through (`$`
    /// for opaque).
    fn surface_style(&mut self, name: &str, rgb: [u8; 3], clear: &str) -> u64 {
        let [r, g, b] = rgb.map(|c| real(f64::from(c) / 255.0));
        let colour = self.add(format!("IFCCOLOURRGB($,{r},{g},{b})"));
        let shading = self.add(format!("IFCSURFACESTYLESHADING(#{colour},{clear})"));
        self.add(format!("IFCSURFACESTYLE({name},.BOTH.,(#{shading}))"))
    }

    fn faceset(&mut self, tris: &[[P3; 3]]) -> u64 {
        self.mesh_item(tris, MeshKind::Solid)
    }

    /// IFC2x3 requires a single representation type for the body.
    /// A surface model can hold both closed and open shells.
    fn object_shape(&mut self, model: &Model, id: Id, at: u64, pieces: &[crate::object::Piece], materials: &mut Vec<u64>) -> Shape {
        if let Some(result) = self.finished(model, id, at, &[], Some(materials)) {
            return result;
        }
        // A symbolic object can have no model geometry. A representation with no items is invalid.
        if pieces.is_empty() {
            return Shape(None);
        }
        let surface_model = self.schema == Schema::Ifc2x3 && pieces.iter().any(|p| p.surface);
        let mut items = Vec::new();
        for piece in pieces {
            let kind = if piece.surface {
                MeshKind::Open
            } else if surface_model {
                MeshKind::Closed
            } else {
                MeshKind::Solid
            };
            let set = self.mesh_item(&piece.tris, kind);
            if !piece.material.trim().is_empty() {
                let (material, style) = self.material_style(model, piece.material.trim());
                if let Some(style) = style {
                    self.add(format!("IFCSTYLEDITEM(#{set},(#{style}),$)"));
                }
                if !materials.contains(&material) {
                    materials.push(material);
                }
            }
            items.push(set);
        }
        if !surface_model {
            return Shape(Some(self.tessellated(&items)));
        }
        let rep = self.add(format!("IFCSHAPEREPRESENTATION(#{},'Body','SurfaceModel',({}))", self.body, refs(&items)));
        Shape(Some(self.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"))))
    }

    /// An indexed surface of triangles, each corner written once.
    fn mesh_item(&mut self, tris: &[[P3; 3]], kind: MeshKind) -> u64 {
        self.coloured_mesh(tris, kind, &[])
    }

    fn coloured_mesh(&mut self, tris: &[[P3; 3]], kind: MeshKind, paint: &[[u8; 3]]) -> u64 {
        let mut index: BTreeMap<[i64; 3], usize> = BTreeMap::new();
        let mut pts: Vec<P3> = Vec::new();
        let mut faces = Vec::new();
        let mut colours = Vec::new();
        let scale = if paint.is_empty() { 1e3 } else { 1e6 };
        for (i, t) in tris.iter().enumerate() {
            let corners: Vec<usize> = t
                .iter()
                .map(|p| {
                    *index.entry(p.map(|x| (x * scale).round() as i64)).or_insert_with(|| {
                        pts.push(*p);
                        pts.len()
                    })
                })
                .collect();
            if let [a, b, c] = corners[..]
                && a != b
                && b != c
                && a != c
            {
                faces.push([a, b, c]);
                if let Some(&colour) = paint.get(i) {
                    colours.push(colour);
                }
            }
        }
        // IFC2x3 has no triangulated face sets. Share the vertices of each shell.
        if self.schema == Schema::Ifc2x3 {
            let points: Vec<u64> =
                pts.iter().map(|p| self.add(format!("IFCCARTESIANPOINT(({},{},{}))", real(p[0]), real(p[1]), real(p[2])))).collect();
            let faces: Vec<u64> = faces
                .iter()
                .map(|face| {
                    let corners: Vec<u64> = face.iter().filter_map(|i| points.get(i - 1).copied()).collect();
                    let lp = self.add(format!("IFCPOLYLOOP(({}))", refs(&corners)));
                    let bound = self.add(format!("IFCFACEOUTERBOUND(#{lp},.T.)"));
                    self.add(format!("IFCFACE((#{bound}))"))
                })
                .collect();
            self.face_styles(&faces, &colours);
            let class = if matches!(kind, MeshKind::Open) { "IFCOPENSHELL" } else { "IFCCLOSEDSHELL" };
            let shell = self.add(format!("{class}(({}))", refs(&faces)));
            return if matches!(kind, MeshKind::Solid) {
                self.add(format!("IFCFACETEDBREP(#{shell})"))
            } else {
                self.add(format!("IFCSHELLBASEDSURFACEMODEL((#{shell}))"))
            };
        }
        let faces: Vec<String> = faces.iter().map(|[a, b, c]| format!("({a},{b},{c})")).collect();
        let coords: Vec<String> = pts.iter().map(|p| format!("({},{},{})", real(p[0]), real(p[1]), real(p[2]))).collect();
        // IFC4.3's has its points' tags after them, none here.
        let tags = if self.schema == Schema::Ifc4x3 { ",$" } else { "" };
        let list = self.add(format!("IFCCARTESIANPOINTLIST3D(({}){tags})", coords.join(",")));
        let closed = if matches!(kind, MeshKind::Open) { ".F." } else { ".T." };
        let set = self.add(format!("IFCTRIANGULATEDFACESET(#{list},$,{closed},({}),$)", faces.join(",")));
        self.face_colours(set, &colours);
        set
    }

    /// What a representation of `faceset`s is: a tessellation, or IFC2x3's B-reps.
    fn meshed(&self) -> &'static str {
        if self.schema == Schema::Ifc2x3 { "'Brep'" } else { "'Tessellation'" }
    }

    /// The material a product is made of, where it is of several (`name` the set's, a STEP string): IFC4's constituent set,
    /// IFC2x3's list.
    fn made_of(&mut self, name: &str, materials: &[u64]) -> u64 {
        if self.schema == Schema::Ifc2x3 {
            return self.add(format!("IFCMATERIALLIST(({}))", refs(materials)));
        }
        let parts: Vec<u64> = materials.iter().map(|x| self.add(format!("IFCMATERIALCONSTITUENT($,$,#{x},$,$)"))).collect();
        self.add(format!("IFCMATERIALCONSTITUENTSET({name},$,({}))", refs(&parts)))
    }

    /// A body of tessellated items.
    fn tessellated(&mut self, items: &[u64]) -> u64 {
        let rep = self.add(format!("IFCSHAPEREPRESENTATION(#{},'Body',{},({}))", self.body, self.meshed(), refs(items)));
        self.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"))
    }

    fn point(&mut self, p: P2) -> u64 {
        self.add(format!("IFCCARTESIANPOINT(({},{}))", real(p.0), real(p.1)))
    }

    /// Axes at `(x, y, z)` with the x axis along `dir`.
    fn axes(&mut self, (x, y, z): (f64, f64, f64), dir: Option<P2>) -> u64 {
        let o = self.add(format!("IFCCARTESIANPOINT(({},{},{}))", real(x), real(y), real(z)));
        match dir {
            Some(d) => {
                let d = self.add(format!("IFCDIRECTION(({},{},0.))", ratio(d.0), ratio(d.1)));
                self.add(format!("IFCAXIS2PLACEMENT3D(#{o},#{},#{d})", self.z))
            }
            None => self.add(format!("IFCAXIS2PLACEMENT3D(#{o},$,$)")),
        }
    }

    /// A placement at `xyz` with its z axis along `z` and its x axis along `x`, relative to `to`: a component tilted with its
    /// work plane.
    fn place_tilted(&mut self, to: u64, (x0, y0, z0): (f64, f64, f64), z: [f64; 3], x: [f64; 3]) -> u64 {
        let o = self.add(format!("IFCCARTESIANPOINT(({},{},{}))", real(x0), real(y0), real(z0)));
        let axis = self.add(format!("IFCDIRECTION(({},{},{}))", ratio(z[0]), ratio(z[1]), ratio(z[2])));
        let along = self.add(format!("IFCDIRECTION(({},{},{}))", ratio(x[0]), ratio(x[1]), ratio(x[2])));
        let a = self.add(format!("IFCAXIS2PLACEMENT3D(#{o},#{axis},#{along})"));
        let at = self.add(format!("IFCLOCALPLACEMENT(#{to},#{a})"));
        self.frame(at, to, [x0, y0, z0], x, z);
        at
    }

    /// A placement at `xyz` with its x axis along `dir`, relative to `to` (none = the world).
    fn place(&mut self, to: Option<u64>, xyz: (f64, f64, f64), dir: Option<P2>) -> u64 {
        let a = self.axes(xyz, dir);
        let parent = to.map_or_else(|| "$".to_string(), |t| format!("#{t}"));
        let at = self.add(format!("IFCLOCALPLACEMENT({parent},#{a})"));
        if let Some(to) = to
            && !self.frames.is_empty()
        {
            let P2(x, y) = dir.unwrap_or(P2(1., 0.));
            self.frame(at, to, [xyz.0, xyz.1, xyz.2], [x, y, 0.], [0., 0., 1.]);
        }
        at
    }

    /// A closed polyline through `ring`.
    fn polyline(&mut self, ring: &[P2]) -> u64 {
        let mut pts: Vec<u64> = ring.iter().map(|p| self.point(*p)).collect();
        pts.extend(pts.first().copied());
        self.add(format!("IFCPOLYLINE(({}))", refs(&pts)))
    }

    /// A rectangle `size` big centred on `centre`, as a profile.
    fn rectangle(&mut self, centre: P2, size: P2) -> u64 {
        let c = self.point(centre);
        let at = self.add(format!("IFCAXIS2PLACEMENT2D(#{c},$)"));
        self.add(format!("IFCRECTANGLEPROFILEDEF(.AREA.,$,#{at},{},{})", real(size.0), real(size.1)))
    }

    /// The profile definition of `section` (a circle of half its width, or a rectangle, centred on the origin), written once: the
    /// material profile set of a type and the bodies of its occurrences share it.
    fn section_profile(&mut self, section: Section) -> u64 {
        if let Some(&written) = self.sections.get(&section) {
            return written;
        }
        let profile = if let Some((key, name)) = &section.profile {
            self.section(&key.profile(), name, (section.width(), section.depth()))
        } else if section.round {
            let c = self.point(P2(0.0, 0.0));
            let centre = self.add(format!("IFCAXIS2PLACEMENT2D(#{c},$)"));
            self.add(format!("IFCCIRCLEPROFILEDEF(.AREA.,$,#{centre},{})", real(section.width() / 2.0)))
        } else {
            self.rectangle(P2(0.0, 0.0), P2(section.width(), section.depth()))
        };
        self.sections.insert(section, profile);
        profile
    }

    /// A steel section `width` by `depth` as IFC's parameterized profile of its shape, named `name`, centred on the box round
    /// it, as OpenArchiStudio's are; a turned one's axes turned half round.
    fn section(&mut self, p: &crate::model::Profile, name: &str, (width, depth): (f64, f64)) -> u64 {
        use crate::profiles::Shape;
        let mut axis = || {
            let c = self.point(P2(0.0, 0.0));
            let x = if p.turned { format!("#{}", self.add("IFCDIRECTION((-1.,0.))")) } else { "$".into() };
            self.add(format!("IFCAXIS2PLACEMENT2D(#{c},{x})"))
        };
        let name = if name.is_empty() { "$".to_string() } else { s(name) };
        let radius = if p.radius > 0.0 { real(p.radius) } else { "$".into() };
        let (w, d) = (real(width), real(depth));
        let record = match p.shape {
            Shape::I => {
                format!("IFCISHAPEPROFILEDEF(.AREA.,{name},#{at},{w},{d},{},{},{radius},$,$)", real(p.web), real(p.flange), at = axis())
            }
            Shape::U => {
                format!("IFCUSHAPEPROFILEDEF(.AREA.,{name},#{at},{d},{w},{},{},{radius},$,$)", real(p.web), real(p.flange), at = axis())
            }
            Shape::L => format!("IFCLSHAPEPROFILEDEF(.AREA.,{name},#{at},{d},{w},{},{radius},$,$)", real(p.thickness), at = axis()),
            Shape::T => {
                format!("IFCTSHAPEPROFILEDEF(.AREA.,{name},#{at},{d},{w},{},{},{radius},$,$,$,$)", real(p.web), real(p.flange), at = axis())
            }
            Shape::Rhs => format!("IFCRECTANGLEHOLLOWPROFILEDEF(.AREA.,{name},#{at},{w},{d},{},$,$)", real(p.thickness), at = axis()),
            Shape::Chs => {
                format!("IFCCIRCLEHOLLOWPROFILEDEF(.AREA.,{name},#{at},{},{})", real(width / 2.0), real(p.thickness), at = axis())
            }
            Shape::Outline => return self.profile(&p.rings(width, depth)[0], &[]),
        };
        self.add(record)
    }

    /// A profile around `outer`, less `holes`.
    fn profile(&mut self, outer: &[P2], holes: &[Vec<P2>]) -> u64 {
        let o = self.polyline(outer);
        if holes.is_empty() {
            return self.add(format!("IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,$,#{o})"));
        }
        let inner: Vec<u64> = holes.iter().map(|h| self.polyline(h)).collect();
        self.add(format!("IFCARBITRARYPROFILEDEFWITHVOIDS(.AREA.,$,#{o},({}))", refs(&inner)))
    }

    /// A body: `profile` swept `depth` along the z axis of placement `at`, which aims it anywhere.
    fn body_along(&mut self, profile: u64, at: u64, depth: f64) -> u64 {
        let solid = self.add(format!("IFCEXTRUDEDAREASOLID(#{profile},#{at},#{},{})", self.z, real(depth)));
        self.swept_body(solid)
    }

    fn swept_body(&mut self, solid: u64) -> u64 {
        let rep = self.add(format!("IFCSHAPEREPRESENTATION(#{},'Body','SweptSolid',(#{solid}))", self.body));
        self.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"))
    }

    /// Axes at the origin with the z axis along `z` and the x axis along `x`, which is square to it.
    fn aim(&mut self, z: P3, x: P3) -> u64 {
        let o = self.add("IFCCARTESIANPOINT((0.,0.,0.))");
        let dir = |w: &mut Step, d: P3| w.add(format!("IFCDIRECTION(({},{},{}))", ratio(d[0]), ratio(d[1]), ratio(d[2])));
        let (z, x) = (dir(self, z), dir(self, x));
        self.add(format!("IFCAXIS2PLACEMENT3D(#{o},#{z},#{x})"))
    }

    /// `Pset_*Common` of something structural: it carries load.
    fn load_bearing(&mut self, ent: u64, pset: &'static str, id: Id) {
        let load = self.add("IFCPROPERTYSINGLEVALUE('LoadBearing',$,IFCBOOLEAN(.T.),$)");
        self.common.entry(id).or_insert((ent, pset, Vec::new())).2.push(load);
    }

    /// A body: `profile` swept `depth` up from `bottom`, plus any extra representations.
    fn body(&mut self, profile: u64, bottom: f64, depth: f64, extra: &[u64]) -> u64 {
        self.bodies(&[(profile, bottom, depth)], extra, None)
    }

    /// A body of solids, each a profile swept `depth` up from `bottom` and styled in `style` when there's one, plus any
    /// extra representations.
    fn bodies(&mut self, solids: &[(u64, f64, f64)], extra: &[u64], style: Option<u64>) -> u64 {
        self.extrusions(solids, extra, style, "Body")
    }

    fn extrusions(&mut self, solids: &[(u64, f64, f64)], extra: &[u64], style: Option<u64>, role: &str) -> u64 {
        let items: Vec<u64> = solids
            .iter()
            .map(|&(profile, bottom, depth)| {
                let at = if bottom == 0.0 { self.world } else { self.axes((0.0, 0.0, bottom), None) };
                let solid = self.add(format!("IFCEXTRUDEDAREASOLID(#{profile},#{at},#{},{})", self.z, real(depth)));
                if let Some(style) = style {
                    self.add(format!("IFCSTYLEDITEM(#{solid},(#{style}),$)"));
                }
                solid
            })
            .collect();
        let rep = self.add(format!("IFCSHAPEREPRESENTATION(#{},'{role}','SweptSolid',({}))", self.body, refs(&items)));
        // Body first: readers that take the first representation get the solid.
        let reps: Vec<u64> = std::iter::once(rep).chain(extra.iter().copied()).collect();
        self.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,({}))", refs(&reps)))
    }

    /// A body of closed shells: around each of the flat counter-clockwise `faces` and its copy
    /// `rise` above; heights from `base`.
    fn breps(&mut self, faces: &[Vec<P3>], base: f64, rise: f64) -> u64 {
        let breps: Vec<u64> = faces.iter().map(|face| self.brep(face, base, rise)).collect();
        self.solid(&breps, &[])
    }

    /// A body of closed shells, plus any extra representations.
    fn solid(&mut self, breps: &[u64], extra: &[u64]) -> u64 {
        let rep = self.add(format!("IFCSHAPEREPRESENTATION(#{},'Body','Brep',({}))", self.body, refs(breps)));
        let reps: Vec<u64> = std::iter::once(rep).chain(extra.iter().copied()).collect();
        self.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,({}))", refs(&reps)))
    }

    /// A closed shell around a ring in plan, counter-clockwise, from one plane up to another;
    /// heights from `base`.
    fn prism(&mut self, ring: &[P2], bottom: &walls::Plane, top: &walls::Plane, base: f64) -> u64 {
        let at = |q: &P2, p: &walls::Plane| [q.0, q.1, p.at(*q) - base];
        let (b, t): (Vec<P3>, Vec<P3>) = ring.iter().map(|q| (at(q, bottom), at(q, top))).unzip();
        self.shell(&b, &t)
    }

    /// Framing `f`'s members, wall, floor or roof `id`'s, each placed in the placement `at` of the framing's frame (its origin,
    /// its `s` axis, at `base`), or a member's own frame in that: a box swept up, or a bevelled or sloped one's closed shell. A
    /// wall's are each an `IfcMember`, a stud, a king, a jack or a cripple a STUD, a plate or a sill a PLATE, a header or
    /// blocking a MEMBER; a floor's joists, rims, trimmers and headers each an `IfcBeam`, a JOIST, and its blocking an
    /// `IfcMember`, a MEMBER; a roof's rafters and trimmers each an `IfcMember`, a RAFTER, and its ridge boards, rims, headers
    /// and blocking `IfcMember`s, MEMBERs (IFC4 has no kind of member for them). Each
    /// has its role for its name and object type and its key for its tag; its GlobalId comes from the host's GUID and its key,
    /// so it stays while the member does. All in the framing's material.
    fn members(&mut self, m: &Model, id: Id, f: &crate::framing::Framing, at: u64, base: f64) -> Vec<u64> {
        use crate::framing::Role;
        let host = self.own.get(&id).map_or(id, |g| fold(*g));
        let floor = matches!(m.elements.get(id), Some(Element::Floor(_)));
        let roof = matches!(m.elements.get(id), Some(Element::Roof(_)));
        let mut out = Vec::new();
        for member in &f.members {
            let ([s0, s1], [a0, a1], [b0, b1], [t0, t1]) = (member.s, member.across, member.bottom, member.top);
            let shape = if b0 == b1 && t0 == t1 {
                let profile = self.rectangle(P2((s0 + s1) / 2.0, (a0 + a1) / 2.0), P2(s1 - s0, a1 - a0));
                self.body(profile, b0 - base, t0 - b0, &[])
            } else {
                let plane = |z0: f64, z1: f64| {
                    let k = (z1 - z0) / (s1 - s0).max(1e-9);
                    walls::Plane { z: z0 - k * s0, g: P2(k, 0.0) }
                };
                let ring = [P2(s0, a0), P2(s1, a0), P2(s1, a1), P2(s0, a1)];
                let brep = self.prism(&ring, &plane(b0, b1), &plane(t0, t1), base);
                self.solid(&[brep], &[])
            };
            let (class, kind) = match member.role {
                Role::Joist | Role::Rim | Role::Trimmer | Role::Header if floor => ("IFCBEAM", "JOIST"),
                Role::Rafter | Role::Trimmer if roof => ("IFCMEMBER", "RAFTER"),
                Role::Rafter => ("IFCMEMBER", "RAFTER"),
                Role::Stud | Role::King | Role::Jack | Role::Cripple => ("IFCMEMBER", "STUD"),
                Role::BottomPlate | Role::TopPlate | Role::Sill => ("IFCMEMBER", "PLATE"),
                Role::Header | Role::Blocking | Role::Joist | Role::Rim | Role::Trimmer | Role::Ridge => ("IFCMEMBER", "MEMBER"),
            };
            // A wall's in its wall's placement, which is the framing's frame. A floor's or a roof's in its own placement,
            // which is in plan: the member's own frame, or the framing's, placed there directly, since IFC2x3 lets a
            // placement place one product and no more, so no placement of the framing's frame alone.
            let place = match (member.frame, floor || roof) {
                (Some([o, x]), true) => self.place(Some(at), (o.0, o.1, 0.0), Some(x)),
                (None, true) => self.place(Some(at), (f.origin.0, f.origin.1, 0.0), Some(f.x_axis)),
                (Some([o, x]), false) => {
                    let (d, y) = (o - f.origin, f.x_axis.perp());
                    self.place(Some(at), (d.dot(f.x_axis), d.dot(y), 0.0), Some(P2(x.dot(f.x_axis), x.dot(y))))
                }
                (None, false) => self.place(Some(at), (0.0, 0.0, 0.0), None),
            };
            let key = member.key.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3));
            let role = s(member.role.name());
            out.push(self.add(format!(
                "{class}({},$,{role},$,{role},#{place},#{shape},{},.{kind}.)",
                self.guid(FRAMING_MEMBER, mix(host ^ key)),
                s(&member.key)
            )));
        }
        if !out.is_empty() && !f.material.is_empty() {
            let material = self.material(m, &f.material);
            self.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,({}),#{material})", self.guid(FRAMING_MATERIALS, id), refs(&out)));
        }
        out
    }

    /// Landings: each a slab from `base` up to its top, placed in `at`; and the treads that are no run's (a curved
    /// flight's, winders, a spiral's, one level with a floor), each a flight of one tread, of the kind `treads` says.
    fn landings(&mut self, l: &stairs::Layout, at: u64, base: f64, id: Id, treads: &str) -> Vec<u64> {
        l.pads
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let pat = self.place(Some(at), (0.0, 0.0, 0.0), None);
                let profile = self.profile(&p.ring, &[]);
                let shape = self.body(profile, 0.0, p.z - base, &[]);
                if p.tread {
                    let guid = self.guid(FLIGHT, self.part(id, 10_000 + i));
                    return self.add(format!("IFCSTAIRFLIGHT({guid},$,'Tread',$,$,#{pat},#{shape},$,1,1,$,$,.{treads}.)"));
                }
                self.add(format!("IFCSLAB({},$,'Landing',$,$,#{pat},#{shape},$,.LANDING.)", self.guid(LANDING, self.part(id, i))))
            })
            .collect()
    }

    /// A railing, placed in `at`: made of its parts, each a product of its own as IFC has it (a rail an `IfcRailing` of kind
    /// HANDRAIL, a post an `IfcMember` POST, a baluster an `IfcMember` BALUSTER, a panel an `IfcPlate` INFILLPANEL), its
    /// shape closed shells and its material its own; the railing itself its rail's top line as its axis (in the `axis`
    /// context); heights from `base`.
    fn railing(&mut self, m: &Model, id: Id, rl: &Railing, at: u64, base: f64, axis: u64) -> u64 {
        let height = m.types.railing.get(&rl.type_name).map_or(0.0, |t| t.height);
        let pts: Vec<u64> = stairs::railing(m, rl)
            .iter()
            .map(|(p, z)| self.add(format!("IFCCARTESIANPOINT(({},{},{}))", real(p.0), real(p.1), real(z + height - base))))
            .collect();
        let line = self.add(format!("IFCPOLYLINE(({}))", refs(&pts)));
        let axis_rep = self.add(format!("IFCSHAPEREPRESENTATION(#{axis},'Axis','Curve3D',(#{line}))"));
        let rat = self.place(Some(at), (0.0, 0.0, 0.0), None);
        let name = s(&rl.type_name);
        let shape = self.shape_or(m, id, rat, &[axis_rep], |w| w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{axis_rep}))")));
        let whole = self.add(format!("IFCRAILING({},$,{name},$,{name},#{rat},{shape},'{id}',.GUARDRAIL.)", self.guid(ELEMENT, id)));
        if m.solid_target(id) {
            return whole;
        }
        // Its parts, the pieces of one part (a panel's along a bend) one product.
        let mut parts: Vec<(crate::model::PartAt, String, Vec<u64>)> = Vec::new();
        for part in crate::railings::parts(m, rl) {
            let breps: Vec<u64> = part.piece.prisms().iter().map(|(ring, bottom, top)| self.prism(ring, bottom, top, base)).collect();
            match parts.iter_mut().find(|(a, ..)| *a == part.at) {
                Some((_, _, all)) => all.extend(breps),
                None => parts.push((part.at, part.material, breps)),
            }
        }
        let mut made = Vec::new();
        let mut by_material: BTreeMap<String, Vec<u64>> = BTreeMap::new();
        for (k, (part, material, breps)) in parts.into_iter().enumerate() {
            let shape = self.solid(&breps, &[]);
            let place = self.place(Some(rat), (0.0, 0.0, 0.0), None);
            let (class, kind, user) = crate::railings::ifc_class(part.kind);
            let label = s(&crate::railings::named(&part));
            let object = user.map_or_else(|| "$".to_string(), s);
            let tag = s(&format!("{id}/{k}"));
            let ent = self.add(format!(
                "{class}({},$,{label},$,{object},#{place},#{shape},{tag},.{kind}.)",
                self.guid(RAILING_PART, mix(id ^ ((k as u64 + 1) << 40)))
            ));
            if !material.is_empty() {
                by_material.entry(material).or_default().push(ent);
            }
            made.push(ent);
        }
        for (k, (material, ents)) in by_material.into_iter().enumerate() {
            let mat = self.material(m, &material);
            self.add(format!(
                "IFCRELASSOCIATESMATERIAL({},$,$,$,({}),#{mat})",
                self.guid(RAILING_PART_MATERIALS, mix(id ^ ((k as u64 + 1) << 40))),
                refs(&ents)
            ));
        }
        if !made.is_empty() {
            self.add(format!("IFCRELAGGREGATES({},$,$,$,#{whole},({}))", self.guid(RAILING_PARTS, id), refs(&made)));
        }
        whole
    }

    /// A closed shell around the flat counter-clockwise `face` and its copy `rise` above, its
    /// faces turned out; heights from `base`.
    fn brep(&mut self, face: &[[f64; 3]], base: f64, rise: f64) -> u64 {
        let ring = |up: f64| -> Vec<[f64; 3]> { face.iter().map(|p| [p[0], p[1], p[2] - base + up]).collect() };
        self.shell(&ring(0.0), &ring(rise))
    }

    /// A closed solid's shell (`model::Polyhedron`): each corner written once, so its faces share their edges; heights
    /// from `base`.
    fn polyhedron(&mut self, (corners, faces): &crate::model::Polyhedron, base: f64) -> u64 {
        let pts: Vec<u64> =
            corners.iter().map(|p| self.add(format!("IFCCARTESIANPOINT(({},{},{}))", real(p[0]), real(p[1]), real(p[2] - base)))).collect();
        let faces: Vec<u64> = faces
            .iter()
            .map(|loops| {
                let bounds: Vec<u64> = loops
                    .iter()
                    .enumerate()
                    .map(|(k, l)| {
                        let refs_: Vec<u64> = l.iter().filter_map(|&i| pts.get(i).copied()).collect();
                        let lp = self.add(format!("IFCPOLYLOOP(({}))", refs(&refs_)));
                        let kind = if k == 0 { "IFCFACEOUTERBOUND" } else { "IFCFACEBOUND" };
                        self.add(format!("{kind}(#{lp},.T.)"))
                    })
                    .collect();
                self.add(format!("IFCFACE(({}))", refs(&bounds)))
            })
            .collect();
        let shell = self.add(format!("IFCCLOSEDSHELL(({}))", refs(&faces)));
        self.add(format!("IFCFACETEDBREP(#{shell})"))
    }

    /// A closed shell from the counter-clockwise `bottom` ring up to `top`, the same points above
    /// it: its faces turned out.
    fn shell(&mut self, bottom: &[[f64; 3]], top: &[[f64; 3]]) -> u64 {
        let mut ring = |pts: &[[f64; 3]]| -> Vec<u64> {
            pts.iter().map(|p| self.add(format!("IFCCARTESIANPOINT(({},{},{}))", real(p[0]), real(p[1]), real(p[2])))).collect()
        };
        let (bottom, top) = (ring(bottom), ring(top));
        let mut loops = vec![bottom.iter().rev().copied().collect(), top.clone()];
        let pairs = || bottom.iter().zip(&top);
        loops.extend(pairs().zip(pairs().cycle().skip(1)).map(|((b0, t0), (b1, t1))| vec![*b0, *b1, *t1, *t0]));
        let faces: Vec<u64> = loops
            .iter()
            .map(|l| {
                let lp = self.add(format!("IFCPOLYLOOP(({}))", refs(l)));
                let bound = self.add(format!("IFCFACEOUTERBOUND(#{lp},.T.)"));
                self.add(format!("IFCFACE((#{bound}))"))
            })
            .collect();
        let shell = self.add(format!("IFCCLOSEDSHELL(({}))", refs(&faces)));
        self.add(format!("IFCFACETEDBREP(#{shell})"))
    }
}

/// A free-form body has no native product class. Only an unambiguous
/// assignment can supply one. Its mesh cannot promise the special
/// representation or decomposition required by a more specific case.
fn morph_class<'a>(m: &'a Model, body: &crate::model::Morph) -> Option<&'a crate::object::IfcClass> {
    let mapping = m.classification.ifc_class(&body.params)?;
    let name = classes::class(&mapping.class)?.0;
    (!name.ends_with("STANDARDCASE") && !name.ends_with("ELEMENTEDCASE")).then_some(mapping)
}

/// The `Pset_*Common` an element's IFC entity carries; none for what has none OpenArchiStudio writes.
fn common_pset(m: &Model, e: &Element) -> Option<&'static str> {
    Some(match e {
        Element::Wall(_) => "Pset_WallCommon",
        Element::Floor(_) | Element::Toposolid(_) => "Pset_SlabCommon",
        Element::Roof(_) => "Pset_RoofCommon",
        Element::Ceiling(_) => "Pset_CoveringCommon",
        Element::Door(_) => "Pset_DoorCommon",
        Element::Window(_) => "Pset_WindowCommon",
        Element::Column(_) | Element::StructuralColumn(_) => "Pset_ColumnCommon",
        Element::Beam(_) => "Pset_BeamCommon",
        Element::Footing(_) | Element::StripFooting(_) => "Pset_FootingCommon",
        Element::Stair(_) => "Pset_StairCommon",
        Element::Ramp(_) => "Pset_RampCommon",
        Element::Railing(_) => "Pset_RailingCommon",
        Element::Shell(_) => "Pset_BuildingElementProxyCommon",
        Element::Morph(body) => match morph_class(m, body).map(|c| c.class.as_str()) {
            None | Some("IFCBUILDINGELEMENTPROXY") => "Pset_BuildingElementProxyCommon",
            Some("IFCSLAB") => "Pset_SlabCommon",
            Some("IFCWALL") => "Pset_WallCommon",
            Some("IFCBEAM") => "Pset_BeamCommon",
            Some("IFCCOLUMN") => "Pset_ColumnCommon",
            Some("IFCROOF") => "Pset_RoofCommon",
            Some("IFCCOVERING") => "Pset_CoveringCommon",
            Some("IFCFOOTING") => "Pset_FootingCommon",
            Some(_) => "Morph",
        },
        _ => return None,
    })
}

/// What the work does to an element, in IFC's words for `Pset_*Common.Status`.
fn ifc_status(m: &Model, e: &Element) -> Option<&'static str> {
    e.params()?;
    let at = |key| phasing::value(m, e, key).and_then(|n| phasing::index(m, n));
    let created = at(phasing::CREATED).unwrap_or(0);
    Some(match at(phasing::DEMOLISHED) {
        Some(d) if d == created => "TEMPORARY",
        Some(_) => "DEMOLISH",
        None if created == 0 => "EXISTING",
        None => "NEW",
    })
}

/// The length round a closed ring, mm.
fn perimeter(ring: &[P2]) -> f64 {
    ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| a.dist(*b)).sum()
}

/// What a beam or a column measures, for its `Qto_BeamBaseQuantities` or `Qto_ColumnBaseQuantities`: its length (a column's
/// height), the area of its section (m²), its outer surface (m²) and its volume (m³). The outer surface is the sides only,
/// perimeter by length, without the two ends, as IFC 4.3 defines it for these sets. IFC gives the gross surface (with the
/// ends) only when the outer surface and the section can't be given apart, so it isn't written: a reader adds two sections.
/// The gross volume is the section by the length. `net` is what `quantities::take` makes of it, which has the member counted between the
/// faces of its columns and the floor over its sides taken off a beam; it is written where there is one (a steel section has none).
fn member_quantities(
    width: f64,
    depth: f64,
    round: bool,
    length: f64,
    profile: Option<&crate::model::Profile>,
    net: Option<f64>,
) -> Vec<(&'static str, &'static str, f64)> {
    let (area, perimeter) = if let Some(p) = profile {
        (p.area(width, depth), p.perimeter(width, depth))
    } else if round {
        (std::f64::consts::PI * width * width / 4.0, std::f64::consts::PI * width)
    } else {
        (width * depth, 2.0 * (width + depth))
    };
    let mut values = vec![
        ("Length", "LENGTH", length),
        ("CrossSectionArea", "AREA", area / 1e6),
        ("OuterSurfaceArea", "AREA", perimeter * length / 1e6),
        ("GrossVolume", "VOLUME", area * length / 1e9),
    ];
    values.extend(net.map(|v| ("NetVolume", "VOLUME", v)));
    values
}

/// What a wall measures, for its `Qto_WallBaseQuantities`: its length along its axis, its thickness and height, its side
/// (length by height, m²) and that less its doors, windows and the voids their objects cut (`Model::quantities`), and
/// both through its thickness (m³), its joins aside. An attached wall has no single height; its volumes follow its
/// clipped prisms, its side areas those volumes over its thickness.
pub fn wall_quantities(m: &Model, id: Id, wl: &crate::model::Wall) -> Vec<(&'static str, &'static str, f64)> {
    wall_quantities_with(m, id, wl, crate::surround::body(m, id).as_ref())
}

fn wall_quantities_with(
    m: &Model,
    id: Id,
    wl: &crate::model::Wall,
    body: Option<&crate::surround::Body>,
) -> Vec<(&'static str, &'static str, f64)> {
    let (length, width) = (wl.axis().length(), m.thickness(wl));
    if wl.axis_only() {
        return vec![("Length", "LENGTH", length)];
    }
    let mut values = vec![("Length", "LENGTH", length), ("Width", "LENGTH", width)];
    if wl.attach_top.is_none() && wl.attach_base.is_none() {
        values.push(("Height", "LENGTH", m.top_z(wl) - m.base_z(wl)));
    }
    let volume = |openings| walls::prisms(m, id, openings).iter().map(walls::prism_volume).sum::<f64>();
    let gross = volume(false);
    let net = if let Some(body) = body {
        body.volume()
    } else if m.solid_target(id) {
        m.volume(id).unwrap_or_else(|| volume(true))
    } else {
        volume(true)
    };
    // Of a type the project doesn't have, it is 0 thick: no side is known from its volume.
    if width > 0.0 {
        values.extend([("GrossSideArea", "AREA", gross / width / 1e6), ("NetSideArea", "AREA", net / width / 1e6)]);
    }
    values.extend([("GrossVolume", "VOLUME", gross / 1e9), ("NetVolume", "VOLUME", net / 1e9)]);
    values
}

/// Grids span storeys, so their placement and containment belong to the building. Each real axis is written once.
fn grids(w: &mut Step, m: &Model, building: u64, building_at: u64, context: u64) {
    let grids: Vec<_> = m.elements.iter().filter_map(|(id, e)| if let Element::Grid(g) = e { Some((*id, g)) } else { None }).collect();
    let Some((first_id, first)) = grids.first() else { return };
    let along = (first.end - first.start).unit();
    let (mut u, mut v, mut lines) = (Vec::new(), Vec::new(), Vec::new());
    for (_, g) in &grids {
        let (a, b) = (w.point(g.start), w.point(g.end));
        let line = w.add(format!("IFCPOLYLINE((#{a},#{b}))"));
        lines.push(line);
        if grids.len() > 1 {
            let axis = w.add(format!("IFCGRIDAXIS({},#{line},.T.)", s(&g.name)));
            if along.cross((g.end - g.start).unit()).abs() < 1e-9 {
                u.push(axis);
            } else {
                v.push(axis);
            }
        }
    }
    let at = w.place(Some(building_at), (0.0, 0.0, 0.0), None);
    let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{context},'Axis','Curve2D',({}))", refs(&lines)));
    let shape = w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"));
    let ent = if grids.len() == 1 {
        w.add(format!("IFCANNOTATION({},$,{},$,'{GRID_AXIS}',#{at},#{shape})", w.guid(ELEMENT, *first_id), s(&first.name)))
    } else {
        // IFC requires U and V to be nonempty. For parallel axes, put the last real axis in V; IRREGULAR promises no
        // rectangular layout. A lone axis instead uses the annotation above: sharing it across U/V violates WR2.
        if v.is_empty()
            && let Some(last) = u.pop()
        {
            v.push(last);
        }
        w.add(format!("IFCGRID({},$,'Grid',$,$,#{at},#{shape},({}),({}),$,.IRREGULAR.)", w.guid(GRID, 0), refs(&u), refs(&v)))
    };
    w.add(format!("IFCRELCONTAINEDINSPATIALSTRUCTURE({},$,$,$,(#{ent}),#{building})", w.guid(GRID_CONTAINS, 0)));
}

/// The model as IFC4, its coordinates the internal ones.
pub fn export(m: &Model) -> String {
    export_with(m, true, Origin::Internal, Schema::Ifc4)
}

/// A plane angle as IFC's compound measure: degrees, minutes, seconds and millionths of a second, all of its sign.
fn compound(deg: f64) -> String {
    let micro = (deg.abs() * 3_600_000_000.0).round() as i64;
    let sign = if deg < 0.0 { -1 } else { 1 };
    let (d, rest) = (micro / 3_600_000_000, micro % 3_600_000_000);
    let (min, rest) = (rest / 60_000_000, rest % 60_000_000);
    let (sec, millionths) = (rest / 1_000_000, rest % 1_000_000);
    format!("({},{},{},{})", sign * d, sign * min, sign * sec, sign * millionths)
}

/// The model as IFC4, its coordinates' origin at `at`, with the active site's true north and, where it names a coordinate
/// reference system, its map conversion from that origin (`IfcMapConversion`, `IfcProjectedCRS`).
pub fn export_at(m: &Model, at: Origin) -> String {
    export_as(m, at, Schema::Ifc4)
}

/// [`export_at`], in `schema`.
pub fn export_as(m: &Model, at: Origin, schema: Schema) -> String {
    export_with(m, true, at, schema)
}

/// [`export_as`], with or without the components referenced in the rooms they stand in.
pub fn export_with(m: &Model, reference_rooms: bool, at: Origin, schema: Schema) -> String {
    let rooms = crate::rooms::Rooms::new(m);
    let own = m.elements.with_guids().map(|(id, g, _)| (id, g)).collect();
    let mut w = Step {
        out: String::new(),
        next: 0,
        uid: m.uid,
        own,
        world: 0,
        z: 0,
        context: 0,
        body: 0,
        frames: BTreeMap::new(),
        materials: BTreeMap::new(),
        common: BTreeMap::new(),
        sets: BTreeMap::new(),
        typed: BTreeMap::new(),
        sections: BTreeMap::new(),
        classified: BTreeMap::new(),
        systems: BTreeMap::new(),
        schema,
        owner: 0,
        mapped: Vec::new(),
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // IFC2x3 requires an owner history of every rooted entity: one for the file, by the project's author with OpenArchiStudio.
    if schema == Schema::Ifc2x3 {
        let info = m.project_info().map(|(_, i)| i);
        let author = info.map(|i| i.author.trim()).filter(|a| !a.is_empty()).unwrap_or("Unknown");
        let organization = info.map(|i| i.organization.trim()).filter(|o| !o.is_empty()).unwrap_or("Unknown");
        let person = w.add(format!("IFCPERSON($,{},$,$,$,$,$,$)", s(author)));
        let organization = w.add(format!("IFCORGANIZATION($,{},$,$,$)", s(organization)));
        let by = w.add(format!("IFCPERSONANDORGANIZATION(#{person},#{organization},$)"));
        let maker = w.add("IFCORGANIZATION($,'OpenArchiStudio',$,$,$)");
        let app = w.add(format!("IFCAPPLICATION(#{maker},'{}','OpenArchiStudio','OpenArchiStudio')", env!("CARGO_PKG_VERSION")));
        w.owner = w.add(format!("IFCOWNERHISTORY(#{by},#{app},$,.NOCHANGE.,$,$,$,{now})"));
    }
    let origin = w.add("IFCCARTESIANPOINT((0.,0.,0.))");
    w.z = w.add("IFCDIRECTION((0.,0.,1.))");
    w.world = w.add(format!("IFCAXIS2PLACEMENT3D(#{origin},$,$)"));
    let co = &m.coordinates;
    // The active site: one map conversion, from the file's origin.
    let g = m.site();
    let map = g.map();
    let (turn_c, turn_s) = (g.rotation.to_radians().cos(), g.rotation.to_radians().sin());
    // The file's origin, as an internal point (none: the shared coordinates' own).
    let from = match at {
        Origin::Internal => Some([0.0; 3]),
        Origin::Base => Some(co.base),
        Origin::Survey => Some(co.survey),
        Origin::Shared => None,
    };
    // True north in the file's axes, where the project has a site: turned from project north in the model's, straight up in
    // the map's.
    let north = match (&m.georeference, from) {
        (None, _) => "$".to_string(),
        (Some(_), Some(_)) => format!("#{}", w.add(format!("IFCDIRECTION(({},{}))", ratio(turn_s), ratio(turn_c)))),
        (Some(_), None) => format!("#{}", w.add("IFCDIRECTION((0.,1.))")),
    };
    let ctx = w.add(format!("IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-05,#{},{north})", w.world));
    w.context = ctx;
    w.body = w.add(format!("IFCGEOMETRICREPRESENTATIONSUBCONTEXT('Body','Model',*,*,*,*,#{ctx},$,.MODEL_VIEW.,$)"));
    let axis = w.add(format!("IFCGEOMETRICREPRESENTATIONSUBCONTEXT('Axis','Model',*,*,*,*,#{ctx},$,.GRAPH_VIEW.,$)"));
    // Where it lies on a map, where a coordinate reference system is named: a projected CRS in metres, and the model context's
    // map conversion to it from the file's origin. IFC4's scale takes the file's unit (mm) to the map's, so it carries the
    // unit with the ground-to-grid scale: 0.9996 in metres is 0.0009996. At the shared origin the file's coordinates are the
    // map's, so the conversion only changes the unit.
    if !g.crs.is_empty() {
        // In its map system's unit, where it names one this version knows: a foot is a unit converted from the metre.
        let to_meter = map.as_ref().map_or(1.0, |i| i.to_meter);
        let metre = w.add("IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.)");
        let unit = if (to_meter - 1.0).abs() < 1e-12 {
            metre
        } else {
            let dims = w.add("IFCDIMENSIONALEXPONENTS(1,0,0,0,0,0,0)");
            let measure = w.add(format!("IFCMEASUREWITHUNIT(IFCLENGTHMEASURE({}),#{metre})", ratio(to_meter)));
            let name = if map.as_ref().is_some_and(|i| i.unit == "US survey foot") { "US SURVEY FOOT" } else { "FOOT" };
            w.add(format!("IFCCONVERSIONBASEDUNIT(#{dims},.LENGTHUNIT.,'{name}',#{measure})"))
        };
        let or_none = |t: &Option<String>| t.as_deref().map_or_else(|| "$".to_string(), s);
        let crs = [
            s(&g.crs),
            or_none(&g.description),
            or_none(&g.geodetic_datum),
            or_none(&g.vertical_datum),
            or_none(&g.map_projection),
            or_none(&g.map_zone),
        ];
        let mm = to_meter * 1000.0;
        let (q, axis, grid) = match from {
            Some(o) => (g.to_shared(o), (turn_c, turn_s), g.scale),
            None => ([0.0; 3], (1.0, 0.0), 1.0),
        };
        let at = [real(q[0] / mm), real(q[1] / mm), real(q[2] / mm), ratio(axis.0), ratio(axis.1)];
        w.map_conversion(ctx, None, crs, unit, at, (1.0 / mm, grid));
    }
    let units = [
        "IFCSIUNIT(*,.LENGTHUNIT.,.MILLI.,.METRE.)",
        "IFCSIUNIT(*,.AREAUNIT.,$,.SQUARE_METRE.)",
        "IFCSIUNIT(*,.VOLUMEUNIT.,$,.CUBIC_METRE.)",
        "IFCSIUNIT(*,.PLANEANGLEUNIT.,$,.RADIAN.)",
    ]
    .map(|u| w.add(u));
    let units = w.add(format!("IFCUNITASSIGNMENT(({}))", refs(&units)));
    // The project's information: its status is the project's phase, and its building's name and address the building's.
    let info = m.project_info();
    let said = |t: &str| if t.is_empty() { "$".to_string() } else { s(t) };
    let phase = said(info.map_or("", |(_, i)| i.status.as_str()));
    let project =
        w.add(format!("IFCPROJECT({},$,{},$,$,$,{phase},(#{ctx}),#{units})", w.spatial(PROJECT, m.spatial_guids.project), s(&m.name)));
    w.map_sets(project);
    let site_at = match from {
        Some(o) => w.place(None, (-o[0], -o[1], -o[2]), None),
        None => {
            let q = g.to_shared([0.0; 3]);
            w.place(None, (q[0], q[1], q[2]), Some(P2(turn_c, turn_s)))
        }
    };
    // Plot boundaries are curves, not solids. Their coordinates are site-local XY; their plan level is metadata.
    let plots: Vec<(Id, &crate::model::PropertyLine)> = m
        .elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::PropertyLine(pl) => Some((*id, pl)),
            _ => None,
        })
        .collect();
    let footprint = if plots.is_empty() {
        "$".to_string()
    } else {
        let plan = w.add(format!("IFCGEOMETRICREPRESENTATIONSUBCONTEXT('FootPrint','Model',*,*,*,*,#{ctx},$,.PLAN_VIEW.,$)"));
        let curves: Vec<u64> = plots
            .iter()
            .map(|(_, pl)| {
                let points: Vec<u64> = pl.points.iter().chain(pl.points.first()).map(|p| w.point(*p)).collect();
                w.add(format!("IFCPOLYLINE(({}))", refs(&points)))
            })
            .collect();
        let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{plan},'FootPrint','Curve2D',({}))", refs(&curves)));
        format!("#{}", w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))")))
    };
    // The site's latitude, longitude and elevation, where its map system is known: of the file's origin, or of the internal one
    // in map coordinates.
    let frames = m.frames();
    let geo = frames.convert(from.unwrap_or([0.0; 3]), crate::coordinates::Frame::Internal, crate::coordinates::Frame::Wgs84).ok();
    let (lat, lon, elevation) = match (geo, from) {
        (Some(w), Some(o)) => (compound(w[1]), compound(w[0]), real(g.to_shared(o)[2])),
        (Some(w), None) => (compound(w[1]), compound(w[0]), real(0.0)),
        (None, _) => ("$".into(), "$".into(), "$".into()),
    };
    let site = w.add(format!(
        "IFCSITE({},$,'Site',$,$,#{site_at},{footprint},$,.ELEMENT.,{lat},{lon},{elevation},$,$)",
        w.spatial(SITE, m.spatial_guids.site)
    ));
    if !plots.is_empty() {
        let total = plots.iter().map(|(_, pl)| geom::area(&pl.points).abs()).sum::<f64>() / 1e6;
        let area = w.add(format!("IFCPROPERTYSINGLEVALUE('TotalArea',$,IFCAREAMEASURE({}),$)", real(total)));
        w.define(site, "Pset_SiteCommon", &[area], (PLOT_PROPERTIES, PLOT_DEFINES), 0);
        let mut metadata = Vec::new();
        for key in ["Names", "Guids", "Levels"] {
            let values: Vec<String> = plots
                .iter()
                .map(|(id, pl)| {
                    let value = match key {
                        "Names" => pl.name.clone(),
                        "Guids" => m.guid(*id).to_string(),
                        _ => pl.level.to_string(),
                    };
                    let kind = if key == "Names" { "IFCTEXT" } else { "IFCLABEL" };
                    format!("{kind}({})", s(&value))
                })
                .collect();
            metadata.push(w.add(format!("IFCPROPERTYLISTVALUE({},$,({}),$)", s(key), values.join(","))));
        }
        w.define(site, PROPERTY_LINES, &metadata, (PLOT_NAMES, PLOT_NAMES_DEFINES), 0);
    }
    let building_at = w.place(Some(site_at), (0.0, 0.0, 0.0), None);
    let building_name = info.map(|(_, i)| i.building.as_str()).filter(|b| !b.is_empty()).unwrap_or(&m.name);
    let address = match info.map(|(_, i)| i.address.as_str()).filter(|a| !a.trim().is_empty()) {
        Some(a) => {
            let lines: Vec<String> = a.lines().map(str::trim).filter(|l| !l.is_empty()).map(s).collect();
            format!("#{}", w.add(format!("IFCPOSTALADDRESS($,$,$,$,({}),$,$,$,$,$)", lines.join(","))))
        }
        None => "$".to_string(),
    };
    let building = w.add(format!(
        "IFCBUILDING({},$,{},$,$,#{building_at},$,$,.ELEMENT.,$,$,{address})",
        w.spatial(BUILDING, m.spatial_guids.building),
        s(building_name)
    ));
    if let Some((_, i)) = info {
        let props: Vec<u64> = crate::project_info::FIELDS
            .iter()
            .filter_map(|(key, label)| Some((*label, i.get(key).filter(|v| !v.is_empty())?)))
            .map(|(label, v)| w.text_property(label, None, v))
            .collect();
        if !props.is_empty() {
            w.define(project, PROJECT_INFO, &props, (INFO, INFO_DEFINES), 0);
        }
    }
    w.add(format!("IFCRELAGGREGATES({},$,$,$,#{project},(#{site}))", w.guid(AGGREGATES, PROJECT)));
    w.add(format!("IFCRELAGGREGATES({},$,$,$,#{site},(#{building}))", w.guid(AGGREGATES, SITE)));

    // Storeys: (entity, placement) by level.
    let mut storeys: BTreeMap<Guid, (u64, u64)> = BTreeMap::new();
    for (id, l) in m.levels() {
        let at = w.place(Some(building_at), (0.0, 0.0, l.elevation), None);
        if !m.solid_operations.is_empty() {
            w.frames.insert(at, solids::Frame::storey(l.elevation));
        }
        let st = w.add(format!("IFCBUILDINGSTOREY({},$,{},$,$,#{at},$,$,.ELEMENT.,{})", w.guid(STOREY, id), s(&l.name), real(l.elevation)));
        storeys.insert(m.guid(id), (st, at));
    }
    let all: Vec<u64> = storeys.values().map(|(st, _)| *st).collect();
    if !all.is_empty() {
        w.add(format!("IFCRELAGGREGATES({},$,$,$,#{building},({}))", w.guid(AGGREGATES, BUILDING), refs(&all)));
    }
    grids(&mut w, m, building, building_at, axis);

    let mut contained: BTreeMap<Guid, Vec<u64>> = BTreeMap::new();
    // The components in each room, by the room's id: contained in their storey, and referenced in its space too.
    let mut in_rooms: BTreeMap<Id, Vec<u64>> = BTreeMap::new();
    let mut spaces: BTreeMap<Guid, Vec<u64>> = BTreeMap::new();
    // Each element's own entity, for what it holds of the project's parameters.
    let mut products: BTreeMap<Id, u64> = BTreeMap::new();
    let mut skylights = BTreeSet::new();
    // The project's information is the project, for its values of the project's parameters.
    if let Some((id, _)) = info {
        products.insert(id, project);
    }
    // Walls as (entity, placement), for the openings in them.
    let mut placed: BTreeMap<Id, (u64, u64)> = BTreeMap::new();
    let mut precut = BTreeSet::new();
    // Floors, ceilings and roofs as (entity, placement, its height), for the shafts through them.
    let mut hosts: BTreeMap<Id, (u64, u64, f64)> = BTreeMap::new();
    // Stairs and ramps as (entity, placement, its height, its parts), for the railings along them.
    let mut wholes: BTreeMap<Id, (u64, u64, f64, Vec<u64>)> = BTreeMap::new();
    // Reinforcing bars as (level, host, entity): aggregated to their host, else in their level.
    let mut bars: Vec<(Guid, Option<Id>, u64)> = Vec::new();
    // Framed walls' and floors' members, by their host: its parts.
    let mut framed: Vec<(Id, Vec<u64>)> = Vec::new();
    // The runs in each system, by its name, for the IfcSystem they are assigned to.
    let mut systems: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    // The boards on each distribution system, by its name, for the IfcDistributionSystem they are assigned to.
    let mut distribution: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    // A member's net volume by the rules of `quantities`, which the schedule's Volume follows too.
    let net_of = |id, e: &Element| {
        if m.solid_target(id) {
            return m.volume(id).map(|v| v / 1e9);
        }
        quantities::take(m, rooms.quantities(), rooms.takeoff(), id, e).map(|t| t.volume_m3)
    };
    for (&id, e) in &m.elements {
        match e {
            Element::Wall(wl) if crate::curtain::pattern(m, wl).is_some() => {
                let Some(&(_, storey)) = storeys.get(&wl.level) else { continue };
                let ent = curtain_wall(&mut w, m, id, wl, storey);
                contained.entry(wl.level).or_default().push(ent);
                products.insert(id, ent);
            }
            Element::Wall(wl) => {
                let Some(&(_, storey)) = storeys.get(&wl.level) else { continue };
                let (path, base) = (wl.axis(), m.own_base(wl));
                // Placed at its start, along the way it sets off: its axis, outline and openings in that frame.
                let u = path.tangent(0.0);
                let local = |p: P2| P2((p - wl.start).dot(u), (p - wl.start).dot(u.perp()));
                let at = w.place(Some(storey), (wl.start.0, wl.start.1, wl.base_offset), Some(u));
                let pts: Vec<u64> = path.points(0.0, path.length(), 0.0).into_iter().map(|p| w.point(local(p))).collect();
                let line = w.add(format!("IFCPOLYLINE(({}))", refs(&pts)));
                let axis_rep = w.add(format!("IFCSHAPEREPRESENTATION(#{axis},'Axis','Curve2D',(#{line}))"));
                // Its outline swept up, mitred where it joins others as the plan's is; attached to a roof or a floor, with an
                // edited profile, or taller than what it joins, a closed shell for each of its prisms.
                let surround = crate::surround::body(m, id);
                let shape = w.shape_or(m, id, at, &[axis_rep], |w| {
                    if wl.axis_only() {
                        return w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{axis_rep}))"));
                    }
                    if let Some(body) = &surround {
                        precut.insert(id);
                        let mut items = Vec::new();
                        for part in &body.parts {
                            let p = &part.solid;
                            let mut ring = p.ring.clone();
                            if geom::area(&ring) < 0.0 {
                                ring.reverse()
                            }
                            let lift = |plane: &walls::Plane| {
                                ring.iter()
                                    .map(|&q| {
                                        let x = local(q);
                                        [x.0, x.1, plane.at(q) - base]
                                    })
                                    .collect::<Vec<_>>()
                            };
                            let item = w.shell(&lift(&p.bottom), &lift(&p.top));
                            if !part.layer.material.is_empty()
                                && let (_, Some(style)) = w.material_style(m, &part.layer.material)
                            {
                                w.add(format!("IFCSTYLEDITEM(#{item},(#{style}),$)"));
                            }
                            items.push(item);
                        }
                        let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{},'Body','Brep',({}))", w.body, refs(&items)));
                        w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep},#{axis_rep}))"))
                    } else if walls::slant::lofted(m, id, None) {
                        // Slanted, or joined to a slanted wall: the pieces it is lofted from, each a closed face set in its frame.
                        let sets: Vec<u64> = walls::slant::pieces(m, id, false, None)
                            .iter()
                            .map(|piece| {
                                let tris: Vec<[P3; 3]> = piece
                                    .iter()
                                    .map(|t| {
                                        t.map(|p| {
                                            let l = local(P2(p[0], p[1]));
                                            [l.0, l.1, p[2] - base]
                                        })
                                    })
                                    .collect();
                                w.faceset(&tris)
                            })
                            .collect();
                        let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{},'Body',{},({}))", w.body, w.meshed(), refs(&sets)));
                        w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep},#{axis_rep}))"))
                    } else if wl.attach_top.is_none()
                        && wl.attach_base.is_none()
                        && wl.profile.is_empty()
                        && walls::cap_heights(m, id, None).is_empty()
                    {
                        let outline: Vec<P2> = walls::outline(m, id).into_iter().map(local).collect();
                        let profile = w.profile(&outline, &[]);
                        w.body(profile, 0.0, m.own_top(wl) - base, &[axis_rep])
                    } else {
                        let breps: Vec<u64> = walls::prisms(m, id, false)
                            .iter()
                            .map(|p| {
                                let mut ring = p.ring.clone();
                                if geom::area(&ring) < 0.0 {
                                    ring.reverse();
                                }
                                let up = |q: &P2, plane: &walls::Plane| {
                                    let l = local(*q);
                                    [l.0, l.1, plane.at(*q) - base]
                                };
                                let (bottom, top): (Vec<_>, Vec<_>) = ring.iter().map(|q| (up(q, &p.bottom), up(q, &p.top))).unzip();
                                w.shell(&bottom, &top)
                            })
                            .collect();
                        let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{},'Body','Brep',({}))", w.body, refs(&breps)));
                        w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep},#{axis_rep}))"))
                    }
                });
                let ent = w.add(format!(
                    "IFCWALL({},$,{},$,{},#{at},{shape},'{id}',.STANDARD.)",
                    w.guid(ELEMENT, id),
                    s(&wl.type_name),
                    s(&wl.type_name)
                ));
                contained.entry(wl.level).or_default().push(ent);
                let mut props = vec![w.text_property("Location", None, wl.location.name())];
                if wl.reference_offset != 0. {
                    props.push(w.typed_property("ReferenceOffset", "IFCLENGTHMEASURE", &real(wl.reference_offset)));
                }
                for (name, to) in [("AttachTop", wl.attach_top), ("AttachBase", wl.attach_base)] {
                    if let Some(to) = to.and_then(|g| m.elements.id(g)) {
                        let global = w.guid(ELEMENT, to);
                        props.push(w.add(format!("IFCPROPERTYSINGLEVALUE({},$,IFCIDENTIFIER({global}),$)", s(name))));
                    }
                }
                w.define(ent, WALL, &props, (WALLED, WALLED_DEFINES), id);
                products.insert(id, ent);
                placed.insert(id, (ent, at));
                w.typed("IFCWALLTYPE", ".STANDARD.", &wl.type_name, ent);
                let values = wall_quantities_with(m, id, wl, surround.as_ref());
                w.quantities(ent, "Qto_WallBaseQuantities", &values, id);
                // Framed, its members are its parts; it keeps its own body, the whole wall, as an assembly's does.
                if !m.solid_target(id)
                    && m.wall_framing(wl).is_some()
                    && let Ok(Some(f)) = crate::framing::wall(m, id)
                {
                    framed.push((id, w.members(m, id, &f, at, base)));
                }
            }
            Element::Floor(f) => {
                let Some(&(_, storey)) = storeys.get(&f.level) else { continue };
                let at = w.place(Some(storey), (0.0, 0.0, 0.0), None);
                // Level, its outline less its openings swept up to its top; sloped or shaped, a shell round each
                // piece of it.
                let depth = m.floor_depth(f);
                let level = m.floor_top(f).g == P2(0.0, 0.0) && f.shape.is_empty();
                let solid = m.shape_solid(f);
                let shape = w.shape_or(m, id, at, &[], |w| {
                    if level {
                        let profile = w.profile(&f.boundary, &f.openings);
                        w.body(profile, f.offset - depth, depth, &[])
                    } else if let Some(solid) = &solid {
                        let brep = w.polyhedron(solid, m.elevation(f.level));
                        w.solid(&[brep], &[])
                    } else {
                        // Whole, as a level one's body is: what it gives up to a wall's layers is off its net volume.
                        let under = |(ring, top): (Vec<P2>, walls::Plane)| walls::Plane { z: top.z - depth, ..top }.lift(&ring);
                        let faces: Vec<Vec<P3>> = m.floor_faces(f).into_iter().map(under).collect();
                        w.breps(&faces, m.elevation(f.level), depth)
                    }
                });
                let ent = w.add(format!(
                    "IFCSLAB({},$,{},$,{},#{at},{shape},'{id}',.FLOOR.)",
                    w.guid(ELEMENT, id),
                    s(&f.type_name),
                    s(&f.type_name)
                ));
                contained.entry(f.level).or_default().push(ent);
                products.insert(id, ent);
                hosts.insert(id, (ent, at, m.elevation(f.level)));
                w.typed("IFCSLABTYPE", ".FLOOR.", &f.type_name, ent);
                if f.structural {
                    w.load_bearing(ent, "Pset_SlabCommon", id);
                }
                // A level slab measures as its outline less its openings and the shafts through it, through its depth; a
                // sloped or shaped one has no one plan area to give, so its depth, and its volumes: its plan through its
                // depth plumb, as its underside follows its top.
                let gross = geom::area(&f.boundary).abs();
                let net = m.plan_area(id).unwrap_or(gross);
                let net_volume = m.volume(id).unwrap_or(net * depth);
                let values = if level {
                    vec![
                        ("Width", "LENGTH", depth),
                        ("Perimeter", "LENGTH", perimeter(&f.boundary)),
                        ("GrossArea", "AREA", gross / 1e6),
                        ("NetArea", "AREA", net / 1e6),
                        ("GrossVolume", "VOLUME", gross * depth / 1e9),
                        ("NetVolume", "VOLUME", net_volume / 1e9),
                    ]
                } else {
                    // A shaped one's, its solid's: under a variable layer its underside is level, so its depth isn't one.
                    let gross_volume = match &solid {
                        Some(_) => m.shape_solid_over(f, &[]).map_or(gross * depth, |s| crate::model::volume(&s)),
                        None => gross * depth,
                    };
                    vec![
                        ("Width", "LENGTH", depth),
                        ("GrossVolume", "VOLUME", gross_volume / 1e9),
                        ("NetVolume", "VOLUME", net_volume / 1e9),
                    ]
                };
                w.quantities(ent, "Qto_SlabBaseQuantities", &values, id);
                // Framed, its members are its parts, placed in its own placement; it keeps its own body, the whole slab.
                if !m.solid_target(id)
                    && m.floor_framing(f).is_some()
                    && let Ok(Some(framing)) = crate::framing::floor::floor(m, id)
                {
                    framed.push((id, w.members(m, id, &framing, at, m.elevation(f.level))));
                }
            }
            Element::Toposolid(t) => {
                let Some(&(_, storey)) = storeys.get(&t.level) else { continue };
                let at = w.place(Some(storey), (0.0, 0.0, 0.0), None);
                let thickness = m.toposolid_thickness(t);
                // Its top's planes and the solid under them: a closed Brep, as Revit writes a terrain slab.
                let shape = w.shape_or(m, id, at, &[], |w| match m.toposolid_solid(t) {
                    Some(solid) => {
                        let brep = w.polyhedron(&solid, m.elevation(t.level));
                        w.solid(&[brep], &[])
                    }
                    None => {
                        let faces: Vec<Vec<P3>> = m.toposolid_slabs(t).into_iter().map(|(face, _)| face).collect();
                        w.breps(&faces, m.elevation(t.level), thickness)
                    }
                });
                let ent = w.add(format!(
                    "IFCSLAB({},$,{},$,{},#{at},{shape},'{id}',.BASESLAB.)",
                    w.guid(ELEMENT, id),
                    s(&t.name),
                    s("Toposolid")
                ));
                contained.entry(t.level).or_default().push(ent);
                products.insert(id, ent);
                hosts.insert(id, (ent, at, m.elevation(t.level)));
                let gross = geom::area(&t.boundary).abs();
                let volume = m.toposolid_volume(t);
                let take = m.solid_target(id).then(|| m.quantities(id)).flatten();
                let values = [
                    ("Width", "LENGTH", thickness),
                    ("Perimeter", "LENGTH", perimeter(&t.boundary)),
                    ("GrossArea", "AREA", gross / 1e6),
                    ("NetArea", "AREA", take.as_ref().map_or(gross, |q| q.areas.net) / 1e6),
                    ("GrossVolume", "VOLUME", volume / 1e9),
                    ("NetVolume", "VOLUME", take.map_or(volume, |q| q.volume) / 1e9),
                ];
                w.quantities(ent, "Qto_SlabBaseQuantities", &values, id);
            }
            Element::Ceiling(c) => {
                let Some(&(_, storey)) = storeys.get(&c.level) else { continue };
                let at = w.place(Some(storey), (0.0, 0.0, 0.0), None);
                // Its outline less its openings swept up through its thickness.
                let shape = w.shape_or(m, id, at, &[], |w| {
                    let profile = w.profile(&c.boundary, &c.openings);
                    w.body(profile, c.offset, m.types.ceiling.get(&c.type_name).map_or(0.0, |t| t.thickness), &[])
                });
                let ent = w.add(format!(
                    "IFCCOVERING({},$,{},$,{},#{at},{shape},'{id}',.CEILING.)",
                    w.guid(ELEMENT, id),
                    s(&c.type_name),
                    s(&c.type_name)
                ));
                contained.entry(c.level).or_default().push(ent);
                products.insert(id, ent);
                w.typed("IFCCOVERINGTYPE", ".CEILING.", &c.type_name, ent);
                hosts.insert(id, (ent, at, m.elevation(c.level)));
                let net = if m.solid_target(id) {
                    m.quantities(id).map_or(0., |q| q.areas.net)
                } else {
                    m.ceiling_slabs(c).iter().flat_map(|(face, rise)| m.less_shafts(face, *rise).0).map(|r| geom::area(&r).abs()).sum()
                };
                let values = [
                    ("Width", "LENGTH", m.types.ceiling.get(&c.type_name).map_or(0.0, |t| t.thickness)),
                    ("GrossArea", "AREA", geom::area(&c.boundary).abs() / 1e6),
                    ("NetArea", "AREA", net / 1e6),
                ];
                w.quantities(ent, "Qto_CoveringBaseQuantities", &values, id);
            }
            Element::Room(r) => {
                let Some(&(_, storey)) = storeys.get(&r.level) else { continue };
                let at = w.place(Some(storey), (0.0, 0.0, 0.0), None);
                // A room that isn't enclosed has no shape to give.
                // As tall as its upper limit and offsets make it, from its base offset; in its colour on plans, if it has one.
                let height = m.room_height(r);
                let shape = match rooms.region(r) {
                    Some(region) => {
                        let profile = w.profile(&region.outer, &region.holes);
                        let style = m.room_colour(r).map(|c| w.surface_style("$", c, "$"));
                        format!("#{}", w.bodies(&[(profile, r.base_offset, height)], &[], style))
                    }
                    None => "$".into(),
                };
                let ent = w.add(format!(
                    "IFCSPACE({},$,{},$,$,#{at},{shape},{},.ELEMENT.,.SPACE.,$)",
                    w.guid(ELEMENT, id),
                    s(&r.number),
                    s(&r.name)
                ));
                // Its areas both ways: gross at the walls' centre lines, net at their faces.
                if let (Some(gross), Some(net)) = (rooms.region_at(r, RoomArea::Centre), rooms.region_at(r, RoomArea::Finish)) {
                    let values = [
                        ("Height", "LENGTH", height),
                        ("GrossPerimeter", "LENGTH", gross.perimeter()),
                        ("NetPerimeter", "LENGTH", net.perimeter()),
                        ("GrossFloorArea", "AREA", gross.area() / 1e6),
                        ("NetFloorArea", "AREA", net.area() / 1e6),
                        ("GrossVolume", "VOLUME", gross.area() * height / 1e9),
                        ("NetVolume", "VOLUME", net.area() * height / 1e9),
                    ];
                    w.quantities(ent, "Qto_SpaceBaseQuantities", &values, id);
                }
                spaces.entry(r.level).or_default().push(ent);
                products.insert(id, ent);
            }
            // A mass: a proxy of object type `Mass`, as Revit writes them, its footprint swept up from its base to its top; lofted,
            // a closed face set, with a property set to say which corner pairs with which.
            Element::Mass(ms) => {
                let Some(&(_, storey)) = storeys.get(&ms.level) else { continue };
                let (bottom, top) = m.span(ms.level, ms.base_offset, ms.top_level, ms.height);
                let at = w.place(Some(storey), (0.0, 0.0, 0.0), None);
                let shape = w.shape_or(m, id, at, &[], |w| {
                    if ms.lofted() {
                        let skin = crate::massing::tris(&ms.footprint(), &ms.top_ring(), (ms.base_offset, ms.base_offset + top - bottom));
                        let set = w.faceset(&skin);
                        w.tessellated(&[set])
                    } else {
                        let profile = w.profile(&ms.footprint(), &[]);
                        w.body(profile, ms.base_offset, top - bottom, &[])
                    }
                });
                let ent = w.add(format!(
                    "IFCBUILDINGELEMENTPROXY({},$,{},$,'Mass',#{at},{shape},'{id}',.USERDEFINED.)",
                    w.guid(ELEMENT, id),
                    s(&ms.name)
                ));
                if ms.lofted() {
                    let loft = serde_json::json!({"bottom": ms.footprint(), "top": ms.top_ring()}).to_string();
                    let prop = w.text_property("Loft", None, &loft);
                    w.define(ent, LOFT, &[prop], (LOFTED, LOFTED_DEFINES), id);
                }
                contained.entry(ms.level).or_default().push(ent);
                products.insert(id, ent);
            }
            // A structural column and an isolated footing are written as a column is, a footing as an IfcFooting; what is
            // structural says it carries load.
            Element::Column(col) | Element::StructuralColumn(col) | Element::Footing(col) => {
                let (Some(&(_, storey)), Some(t)) = (storeys.get(&col.level), m.column_type(e)) else { continue };
                let (bottom, top) = m.column_span(e);
                let at = w.place(Some(storey), (col.at.0, col.at.1, col.base_offset), Some(heading(col.angle)));
                // Its section is its type's, which the type's material profile set holds too.
                let section = Section::new(t.width, t.depth, t.round).with_profile(t.profile.as_ref());
                let shape = w.shape_or(m, id, at, &[], |w| {
                    if !t.steps.is_empty() {
                        let solids = t
                            .sections(bottom, top)
                            .map(|(lo, hi, width, depth)| {
                                let profile = w.section_profile(Section::new(width, depth, false));
                                (profile, lo - bottom, hi - lo)
                            })
                            .collect::<Vec<_>>();
                        return w.bodies(&solids, &[], None);
                    }
                    let profile = w.section_profile(section.clone());
                    w.body(profile, 0.0, top - bottom, &[])
                });
                let (class, kind) =
                    if matches!(e, Element::Footing(_)) { ("IFCFOOTING", ".PAD_FOOTING.") } else { ("IFCCOLUMN", ".COLUMN.") };
                let ent = w.add(format!(
                    "{class}({},$,{},$,{},#{at},{shape},'{id}',{kind})",
                    w.guid(ELEMENT, id),
                    s(&col.type_name),
                    s(&col.type_name)
                ));
                contained.entry(col.level).or_default().push(ent);
                products.insert(id, ent);
                match e {
                    Element::StructuralColumn(_) => w.load_bearing(ent, "Pset_ColumnCommon", id),
                    Element::Footing(_) => w.load_bearing(ent, "Pset_FootingCommon", id),
                    _ => {}
                }
                // Placed by the middle of its section: the mid-depth centre, 5.
                if matches!(e, Element::Footing(_)) {
                    w.typed_member("IFCFOOTINGTYPE", ".PAD_FOOTING.", &col.type_name, (section, String::new()), 5, ent);
                    let area = if t.round { std::f64::consts::PI * t.width * t.width / 4.0 } else { t.width * t.depth };
                    let volume = area * (top - bottom) / 1e9;
                    let values = [
                        ("Length", "LENGTH", t.width),
                        ("Width", "LENGTH", if t.round { t.width } else { t.depth }),
                        ("Height", "LENGTH", top - bottom),
                        ("GrossVolume", "VOLUME", volume),
                        ("NetVolume", "VOLUME", net_of(id, e).unwrap_or(volume)),
                    ];
                    w.quantities(ent, "Qto_FootingBaseQuantities", &values, id);
                } else if !t.steps.is_empty() {
                    // There is no single material profile or cross-section
                    // area that describes every height of this occurrence.
                    w.typed("IFCCOLUMNTYPE", ".COLUMN.", &col.type_name, ent);
                    let mut volume = 0.;
                    let mut outer = 0.;
                    for (lo, hi, width, depth) in t.sections(bottom, top) {
                        volume += width * depth * (hi - lo) / 1e9;
                        outer += 2. * (width + depth) * (hi - lo) / 1e6;
                    }
                    let values = [
                        ("Length", "LENGTH", top - bottom),
                        ("OuterSurfaceArea", "AREA", outer),
                        ("GrossVolume", "VOLUME", volume),
                        ("NetVolume", "VOLUME", net_of(id, e).unwrap_or(volume)),
                    ];
                    w.quantities(ent, "Qto_ColumnBaseQuantities", &values, id);
                } else {
                    w.typed_member("IFCCOLUMNTYPE", ".COLUMN.", &col.type_name, (section, String::new()), 5, ent);
                    let values = member_quantities(t.width, t.depth, t.round, top - bottom, t.profile.as_ref(), net_of(id, e));
                    w.quantities(ent, "Qto_ColumnBaseQuantities", &values, id);
                }
            }
            // A framing member: its box swept from its start along its axis, its section's x along its width and y along its
            // depth. A stud is an IfcMember, a joist an IfcBeam, a rafter or a ridge an IfcBeam whose object type says which.
            Element::FramingMember(mb) => {
                use crate::framing::Role;
                let (Some(level), Some((axis, _))) = (m.level_of(e), crate::commands::unit3(mb.axis())) else { continue };
                let Some(&(_, storey)) = storeys.get(&level) else { continue };
                let elevation = m.elevation(level);
                let at = w.place(Some(storey), (mb.start[0], mb.start[1], mb.start[2] - elevation), None);
                let (wide, deep) = (mb.full_width(), mb.full_depth());
                let shape = w.shape_or(m, id, at, &[], |w| {
                    let profile = w.rectangle(P2(-wide / 2.0, -deep / 2.0), P2(wide, deep));
                    let along = w.aim(axis, mb.width_axis);
                    w.body_along(profile, along, mb.length())
                });
                let (class, kind, object) = match mb.role {
                    Role::Joist | Role::Rim | Role::Trimmer => ("IFCBEAM", ".JOIST.", None),
                    Role::Rafter => ("IFCBEAM", ".BEAM.", Some("Rafter")),
                    Role::Ridge => ("IFCBEAM", ".BEAM.", Some("Ridge")),
                    Role::Stud | Role::King | Role::Jack | Role::Cripple => ("IFCMEMBER", ".STUD.", None),
                    Role::BottomPlate | Role::TopPlate | Role::Sill => ("IFCMEMBER", ".PLATE.", None),
                    Role::Header | Role::Blocking => ("IFCMEMBER", ".MEMBER.", None),
                };
                let role = s(mb.role.name());
                let object = s(object.unwrap_or(mb.role.name()));
                // Its GlobalId comes from its host's or its system's GUID and its key, so it stays while the member does.
                let owner = mb
                    .host
                    .or_else(|| {
                        mb.system.and_then(|g| m.elements.get(g)).and_then(|e| match e {
                            Element::FramingSystem(sys) => sys.host,
                            _ => None,
                        })
                    })
                    .or(mb.system);
                let key = mb.key.bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3));
                let base =
                    owner.and_then(|g| m.elements.id(g)).map_or_else(|| fold(m.guid(id)), |hid| w.own.get(&hid).map_or(hid, |g| fold(*g)));
                let ent = w.add(format!(
                    "{class}({},$,{role},$,{object},#{at},{shape},{},{kind})",
                    w.guid(FRAMING_MEMBER, mix(base ^ key)),
                    s(&mb.key)
                ));
                contained.entry(level).or_default().push(ent);
                products.insert(id, ent);
                let mut values = vec![
                    ("Length", "LENGTH", mb.length()),
                    ("Width", "LENGTH", wide),
                    ("Depth", "LENGTH", deep),
                    ("Volume", "VOLUME", net_of(id, e).unwrap_or_else(|| mb.volume() / 1e9)),
                ];
                if let Some(mass) = mb.mass() {
                    values.push(("GrossWeight", "WEIGHT", mass));
                }
                let quantities = if matches!(class, "IFCBEAM") { "Qto_BeamBaseQuantities" } else { "Qto_MemberBaseQuantities" };
                w.quantities(ent, quantities, &values, id);
                if !mb.material.trim().is_empty() {
                    let material = w.material(m, &mb.material);
                    w.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,(#{ent}),#{material})", w.guid(FRAMING_MATERIALS, id)));
                }
            }
            // A run: its section swept along its axis, in its material, a member of the system it is in.
            // See the plan and the 3D view for its joints: the file keeps the line and the section a reader
            // comes back to, whatever the mitres show on screen.
            crate::model::run_arm!(r) => {
                let (Some(&(_, storey)), Some(t), Some(g), Some((class, kind))) =
                    (storeys.get(&r.level), m.run_type(e), m.run_geom(e), crate::runs::ifc(e.category()))
                else {
                    continue;
                };
                // Placed at the start of its centre line; its section's x across it, level, its y up.
                let at = w.place(Some(storey), (g.a[0], g.a[1], g.a[2] - m.elevation(r.level)), None);
                // A beam's section is its type's, which the type's material profile set holds too.
                let section = Section::new(g.width, g.depth, g.round).with_profile(t.profile.as_ref());
                let shape = w.shape_or(m, id, at, &[], |w| {
                    let profile = if matches!(e, Element::Beam(_)) {
                        w.section_profile(section.clone())
                    } else if g.round {
                        let c = w.point(P2(0.0, 0.0));
                        let centre = w.add(format!("IFCAXIS2PLACEMENT2D(#{c},$)"));
                        w.add(format!("IFCCIRCLEPROFILEDEF(.AREA.,$,#{centre},{})", real(g.width / 2.0)))
                    } else {
                        w.rectangle(P2(0.0, 0.0), P2(g.width, g.depth))
                    };
                    if g.in_plan
                        && let Some((_, radius, _, sweep)) = r.plan_axis().arc()
                    {
                        // The profile's local X is vertical, Y points right.
                        // Revolve about the vertical through the centre in that frame.
                        let t = r.plan_axis().tangent(0.);
                        let position = w.aim([t.0, t.1, 0.], [0., 0., 1.]);
                        let centre = w.add(format!("IFCCARTESIANPOINT((0.,{},0.))", real(-sweep.signum() * radius)));
                        let up = w.add(format!("IFCDIRECTION(({},0.,0.))", real(sweep.signum())));
                        let axis = w.add(format!("IFCAXIS1PLACEMENT(#{centre},#{up})"));
                        let solid = w.add(format!("IFCREVOLVEDAREASOLID(#{profile},#{position},#{axis},{})", ratio(sweep.abs())));
                        return w.swept_body(solid);
                    }
                    let axis = crate::view3d::unit(crate::view3d::sub(g.b, g.a));
                    let across = if g.vertical() { [1.0, 0.0, 0.0] } else { crate::view3d::unit([-axis[1], axis[0], 0.0]) };
                    let along = w.aim(axis, across);
                    w.body_along(profile, along, g.length())
                });
                let ent = w.add(format!(
                    "{class}({},$,{},$,{},#{at},{shape},'{id}',{kind})",
                    w.guid(ELEMENT, id),
                    s(&r.type_name),
                    s(&r.type_name)
                ));
                contained.entry(r.level).or_default().push(ent);
                products.insert(id, ent);
                match e {
                    Element::Beam(_) => {
                        w.load_bearing(ent, "Pset_BeamCommon", id);
                        // Placed by the line its heights are on, the top, the middle or the bottom of its section.
                        let cardinal = cardinal_point(r.justify, g.vertical());
                        w.typed_member("IFCBEAMTYPE", ".BEAM.", &r.type_name, (section, t.material.clone()), cardinal, ent);
                        let values = member_quantities(g.width, g.depth, g.round, g.length(), t.profile.as_ref(), net_of(id, e));
                        w.quantities(ent, "Qto_BeamBaseQuantities", &values, id);
                    }
                    Element::StripFooting(_) => {
                        w.load_bearing(ent, "Pset_FootingCommon", id);
                        let area = if g.round { std::f64::consts::PI * g.width * g.width / 4.0 } else { g.width * g.depth };
                        let volume = area * g.length() / 1e9;
                        let values = [
                            ("Length", "LENGTH", g.length()),
                            ("Width", "LENGTH", g.width),
                            ("Height", "LENGTH", g.depth),
                            ("CrossSectionArea", "AREA", area / 1e6),
                            ("GrossVolume", "VOLUME", volume),
                            ("NetVolume", "VOLUME", net_of(id, e).unwrap_or(volume)),
                        ];
                        w.quantities(ent, "Qto_FootingBaseQuantities", &values, id);
                    }
                    // A pipe, duct, conduit, tray, wire or cable: its type is of the segment class it is written as.
                    _ => w.typed(&format!("{class}TYPE"), kind, &r.type_name, ent),
                }
                // A beam's material is in its type's material profile set; the others' is the material itself.
                if !t.material.is_empty() && !matches!(e, Element::Beam(_)) {
                    let material = w.material(m, &t.material);
                    w.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,(#{ent}),#{material})", w.guid(RUN_MATERIALS, id)));
                }
                if !r.system.is_empty() {
                    systems.entry(&r.system).or_default().push(ent);
                }
                // Where its heights are on its section, and which category it is, for a reader that finds only a class.
                let props = [w.text_property("Justification", None, r.justify.word()), w.text_property("Category", None, e.category())];
                w.define(ent, RUN, &props, (RUN_PROPERTIES, RUN_DEFINES), id);
            }
            // IFC4 has no shell: a proxy that says it is one, each layer a body of its own.
            Element::Shell(sh) => {
                let Some(&(_, storey)) = storeys.get(&sh.level) else { continue };
                let pieces = sh.local_solids(m);
                if pieces.is_empty() && !m.solid_target(id) {
                    continue;
                }
                let at = w.place(Some(storey), (sh.at.0, sh.at.1, sh.offset), Some(heading(sh.angle)));
                let mut made_of = Vec::new();
                let shape = w.object_shape(m, id, at, &pieces, &mut made_of);
                let (guid, name) = (w.guid(ELEMENT, id), s(&sh.type_name));
                let ent = w.add(format!("IFCBUILDINGELEMENTPROXY({guid},$,{name},$,'Shell',#{at},{shape},'{id}',.NOTDEFINED.)"));
                contained.entry(sh.level).or_default().push(ent);
                products.insert(id, ent);
                w.typed("IFCBUILDINGELEMENTPROXYTYPE", ".NOTDEFINED.", &sh.type_name, ent);
                let relating = match made_of.as_slice() {
                    [] => None,
                    [one] => Some(*one),
                    many => Some(w.made_of(&name, many)),
                };
                if let Some(r) = relating {
                    w.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,(#{ent}),#{r})", w.guid(COMPONENT_MATERIALS, id)));
                }
                let values = [
                    ("NetSurfaceArea", "AREA", sh.surface_area(m) / 1e6),
                    ("NetVolume", "VOLUME", net_of(id, e).unwrap_or_else(|| sh.volume(m) / 1e9)),
                ];
                w.quantities(ent, "Qto_BuildingElementProxyQuantities", &values, id);
            }
            // A body of any shape: a proxy that says it is a morph, its faces in what they show.
            Element::Morph(shaped) => {
                let Some(&(_, storey)) = storeys.get(&shaped.level) else { continue };
                let pieces = shaped.local_pieces(m);
                if pieces.is_empty() && !m.solid_target(id) {
                    continue;
                }
                let at = w.place(Some(storey), (shaped.at.0, shaped.at.1, shaped.offset), Some(heading(shaped.angle)));
                let shape = w.object_shape(m, id, at, &pieces, &mut Vec::new());
                let (guid, name) = (w.guid(ELEMENT, id), s(m.language.word("Morph")));
                let (entity, kind, object) = morph_class(m, shaped)
                    .map_or_else(|| ("IFCBUILDINGELEMENTPROXY".into(), ".NOTDEFINED.".into(), None), crate::object::IfcClass::product);
                let object = object.as_deref().map_or_else(|| "'Morph'".to_string(), s);
                let tail = classes::class(&entity).map_or_else(|| format!(",{kind}"), |c| classes::fill(c.1, &kind));
                let ent = w.add(format!("{entity}({guid},$,{name},$,{object},#{at},{shape},'{id}'{tail})"));
                contained.entry(shaped.level).or_default().push(ent);
                products.insert(id, ent);
                if !shaped.material.is_empty() {
                    let material = w.material(m, &shaped.material);
                    w.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,(#{ent}),#{material})", w.guid(COMPONENT_MATERIALS, id)));
                }
                let values = [
                    ("NetSurfaceArea", "AREA", shaped.surface_area(m) / 1e6),
                    ("NetVolume", "VOLUME", net_of(id, e).unwrap_or_else(|| shaped.volume(m) / 1e9)),
                ];
                // A free-form body's total surface is not a slab's plan area.
                let quantities =
                    if entity == "IFCBUILDINGELEMENTPROXY" { "Qto_BuildingElementProxyQuantities" } else { "Morph Quantities" };
                w.quantities(ent, quantities, &values, id);
            }
            // Use the object's category, variant and material for each form.
            Element::Component(cp) => {
                let (Some(&(_, storey)), Some(f)) = (storeys.get(&cp.level), m.objects.get(&cp.object)) else { continue };
                let pieces = m.component_local_pieces(cp);
                if pieces.is_empty() && !m.solid_target(id) {
                    continue;
                }
                // Upright, turned about z; tilted with its work plane, its own axes. Its pieces are in its object's axes, so it
                // is placed where their zero is ([`Model::component_placement`]): its insertion point less its object's origin.
                let placed = m.component_placement(cp);
                let zero: [f64; 3] = std::array::from_fn(|i| placed.origin[i] - placed.insertion[i]);
                let xyz = (cp.at.0 + zero[0], cp.at.1 + zero[1], cp.offset + zero[2]);
                let at = if placed.upright {
                    w.place(Some(storey), xyz, Some(heading(cp.angle)))
                } else {
                    w.place_tilted(storey, xyz, placed.axes[2], placed.axes[0])
                };
                let mut made_of = Vec::new();
                let shape = w.object_shape(m, id, at, &pieces, &mut made_of);
                // A door's or a window's object is placed in a wall, never as a component.
                // A library component with neither a native product class nor
                // an explicit IFC class can inherit one from its placement.
                let assigned = if f.category == crate::object::Category::Generic && f.remembered().is_none() {
                    m.classification.ifc_class(&cp.params)
                } else {
                    None
                };
                let (entity, kind, object_type) = assigned.map_or_else(|| f.ifc(), |mapping| mapping.product());
                let label = format!("{}:{}", cp.object, cp.type_name);
                let name = s(&label);
                let object = object_type.map_or_else(|| name.clone(), |o| s(&o));
                // What follows its tag, as IFC4 has its class: its predefined type, and what comes round it.
                let class = classes::class(&entity);
                let mut tail = class.map_or_else(|| format!(",{kind}"), |c| classes::fill(c.1, &kind));
                if entity == "IFCWINDOW" && kind == ".SKYLIGHT." {
                    skylights.insert(id);
                    // A roof window's nominal length follows the slope, the component's local Y.
                    if let Ok(values) = f.values(&cp.type_name, &cp.params) {
                        let dimension = |name: &str| match values.get(name) {
                            Some(crate::object::Val::Number(n)) if *n > 0. => real(*n),
                            _ => "$".to_string(),
                        };
                        tail = format!(",{},{},{kind},$,$", dimension("Depth"), dimension("Width"));
                    }
                }
                let ent = w.add(format!("{entity}({},$,{name},$,{object},#{at},{shape},'{id}'{tail})", w.guid(ELEMENT, id)));
                contained.entry(cp.level).or_default().push(ent);
                // Also in the room its object's room calculation point (else its insertion point) is in.
                if let Some(room) = rooms.component(cp) {
                    in_rooms.entry(room).or_default().push(ent);
                }
                products.insert(id, ent);
                let omniclass = f.omniclass.as_ref().map(|o| (o.number.clone(), o.title.clone()));
                // Its type object, of the class it is written as, where IFC4 has one: with its object's kind's predefined type,
                // or the one it remembers but `USERDEFINED` (which a type object would have to say), else none defined.
                let says = assigned.is_some() || f.kind.is_some() || f.remembered().is_some();
                let type_kind = if kind.is_empty() || says && kind != ".USERDEFINED." { &kind } else { ".NOTDEFINED." };
                if let Some(attributes) = class.and_then(|c| c.2) {
                    let (before, after) = classes::around(attributes);
                    w.typed_with(&format!("{entity}TYPE"), &before, type_kind, &after, &label, ent);
                    if omniclass.is_some() {
                        let key = (format!("{entity}TYPE"), before, after, label.clone(), None);
                        if let Some(b) = w.typed.get_mut(&key) {
                            b.omniclass = omniclass;
                        }
                    }
                } else if let Some(o) = omniclass {
                    // No type object to classify: the occurrence is.
                    w.classified.entry(o).or_default().push(ent);
                }
                // What it's made of: its material, or the set of them.
                let relating = match made_of.as_slice() {
                    [] => None,
                    [one] => Some(*one),
                    many => Some(w.made_of(&name, many)),
                };
                if let Some(r) = relating {
                    w.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,(#{ent}),#{r})", w.guid(COMPONENT_MATERIALS, id)));
                }
                // A board's own data: in a property set of OpenArchiStudio's, and its system an IfcDistributionSystem it is assigned to.
                if let Some(panel) = &cp.panel {
                    let mut props = Vec::new();
                    if let Some(amps) = panel.mains {
                        props.push(w.add(format!("IFCPROPERTYSINGLEVALUE('Mains',$,IFCELECTRICCURRENTMEASURE({}),$)", real(amps))));
                    }
                    if let Some(n) = panel.slots {
                        props.push(w.add(format!("IFCPROPERTYSINGLEVALUE('Slots',$,IFCINTEGER({n}),$)")));
                    }
                    if let Some(name) = &panel.distribution {
                        props.push(w.text_property("DistributionSystem", None, name));
                        distribution.entry(name).or_default().push(ent);
                    }
                    if let Some(up) = panel.supply_from {
                        props.push(w.text_property(
                            "SupplyFrom",
                            Some("The GlobalId of the board that supplies this one"),
                            &compress(up.as_u128()),
                        ));
                    }
                    if !props.is_empty() {
                        w.define(ent, PANEL, &props, (PANEL_PROPERTIES, PANEL_DEFINES), id);
                    }
                }
            }
            Element::Stair(st) => {
                let Some(&(_, storey)) = storeys.get(&st.level) else { continue };
                let (base, l) = (m.elevation(st.level), stairs::stair(m, st));
                let at = w.place(Some(storey), (0.0, 0.0, 0.0), None);
                let shape = w.finished(m, id, at, &[], None).unwrap_or_default();
                let ent = w.add(format!("IFCSTAIR({},$,'Stair',$,$,#{at},{shape},'{id}',{})", w.guid(ELEMENT, id), stair_shape(st)));
                contained.entry(st.level).or_default().push(ent);
                products.insert(id, ent);
                let (risers, riser, _) = m.flight(st);
                let kind = m.types.stair.get(&st.type_name);
                let nosing = kind.map_or(0.0, |t| stairs::nosing(t, st));
                let waist = kind.map_or(0.0, |t| t.slab());
                let held = crate::codes::limits(m, st).rules;
                let treads = if st.spiral.is_some() {
                    "SPIRAL"
                } else if st.path.iter().any(|s| s.arc != 0.0) {
                    "CURVED"
                } else {
                    "WINDER"
                };
                let mut parts = Vec::new();
                let mut flights = Vec::new();
                // A modified stair carries the finished body as one occurrence.
                // Its original flights and finishes would draw it a second time.
                match (!m.solid_target(id)).then(|| stairs::parts_tagged(m, st)) {
                    None => {}
                    // Built as its type builds it: each solid in the flight, the landing or the stringers it is part of.
                    Some(Some(solids)) => {
                        use stairs::PartKind as K;
                        let inside = |ring: &[P2], q: P2| geom::contains(ring, q);
                        let mut of_run: Vec<Vec<u64>> = vec![Vec::new(); l.runs.len()];
                        let mut of_pad: Vec<Vec<u64>> = vec![Vec::new(); l.pads.len()];
                        let mut members = Vec::new();
                        for (k, ring, bottom, top) in &solids {
                            let c = geom::centroid(ring);
                            let brep = w.prism(ring, bottom, top, base);
                            if *k == K::Supports {
                                members.push(brep);
                                continue;
                            }
                            // Its flight: the run it lies over (a nosing reaches a little past it), else the landing or tread under it.
                            let run = l.runs.iter().position(|r| {
                                let along = (c - r.start).dot(r.u);
                                let across = (c - r.start).dot(r.u.perp()).abs();
                                (-r.going() * 0.5..=r.length + 1.0).contains(&along) && across <= r.width / 2.0 + 1.0 && *k != K::Landings
                            });
                            let pad = l.pads.iter().position(|p| inside(&p.ring, c));
                            match (run, pad) {
                                (Some(i), _) => of_run.get_mut(i).map(|v| v.push(brep)),
                                (None, Some(j)) => of_pad.get_mut(j).map(|v| v.push(brep)),
                                (None, None) => of_run.first_mut().or(of_pad.first_mut()).map(|v| v.push(brep)),
                            };
                        }
                        for (i, (run, breps)) in l.runs.iter().zip(of_run).enumerate() {
                            if breps.is_empty() {
                                continue;
                            }
                            let each = if run.risers > 0 { (run.z.1 - run.z.0) / f64::from(run.risers) } else { 0.0 };
                            let going = if run.risers > 1 { run.going() } else { st.tread };
                            let shape = w.solid(&breps, &[]);
                            let fat = w.place(Some(at), (0.0, 0.0, 0.0), None);
                            let f = w.add(format!(
                                "IFCSTAIRFLIGHT({},$,{},$,$,#{fat},#{shape},$,{},{},{},{},.STRAIGHT.)",
                                w.guid(FLIGHT, w.part(id, i)),
                                s(&format!("Flight {}", i + 1)),
                                run.risers,
                                run.risers.saturating_sub(1),
                                real(each),
                                real(going)
                            ));
                            flights.push((f, run.risers, each, going, run.length, w.part(id, i)));
                            parts.push(f);
                        }
                        for (j, (pad, breps)) in l.pads.iter().zip(of_pad).enumerate() {
                            if breps.is_empty() {
                                continue;
                            }
                            let shape = w.solid(&breps, &[]);
                            let pat = w.place(Some(at), (0.0, 0.0, 0.0), None);
                            parts.push(if pad.tread {
                                let guid = w.guid(FLIGHT, w.part(id, 10_000 + j));
                                w.add(format!("IFCSTAIRFLIGHT({guid},$,'Tread',$,$,#{pat},#{shape},$,1,1,{},$,.{treads}.)", real(riser)))
                            } else {
                                w.add(format!("IFCSLAB({},$,'Landing',$,$,#{pat},#{shape},$,.LANDING.)", w.guid(LANDING, w.part(id, j))))
                            });
                        }
                        if !members.is_empty() {
                            let shape = w.solid(&members, &[]);
                            let mat = w.place(Some(at), (0.0, 0.0, 0.0), None);
                            parts.push(
                                w.add(format!("IFCMEMBER({},$,'Stringer',$,$,#{mat},#{shape},$,.STRINGER.)", w.guid(STAIR_MEMBERS, id))),
                            );
                        }
                    }
                    // A stair of no type: each tread a block from the floor up to it, as in 3D; its landings.
                    Some(None) => {
                        for (i, run) in l.runs.iter().enumerate() {
                            let each = if run.risers > 0 { (run.z.1 - run.z.0) / f64::from(run.risers) } else { 0.0 };
                            let fat = w.place(Some(at), (run.start.0, run.start.1, run.z.0 - base), Some(run.u));
                            let steps: Vec<(u64, f64, f64)> = (1..run.risers)
                                .map(|k| {
                                    let k = f64::from(k);
                                    (
                                        w.rectangle(P2((k - 0.5) * run.going(), 0.0), P2(run.going(), run.width)),
                                        base - run.z.0,
                                        run.z.0 - base + k * each,
                                    )
                                })
                                .collect();
                            let shape = w.bodies(&steps, &[], None);
                            let going = if run.risers > 1 { run.going() } else { st.tread };
                            let f = w.add(format!(
                                "IFCSTAIRFLIGHT({},$,{},$,$,#{fat},#{shape},$,{},{},{},{},.STRAIGHT.)",
                                w.guid(FLIGHT, w.part(id, i)),
                                s(&format!("Flight {}", i + 1)),
                                run.risers,
                                run.risers.saturating_sub(1),
                                real(each),
                                real(going)
                            ));
                            flights.push((f, run.risers, each, going, run.length, w.part(id, i)));
                            parts.push(f);
                        }
                        parts.extend(w.landings(&l, at, base, id, treads));
                    }
                }
                // The finishes its type lays over its treads, risers and landings: a covering, one of its parts.
                let covers = if m.solid_target(id) { Vec::new() } else { stairs::covers(m, st) };
                if !covers.is_empty() {
                    let breps: Vec<u64> = covers.iter().map(|(ring, bottom, top)| w.prism(ring, bottom, top, base)).collect();
                    let shape = w.solid(&breps, &[]);
                    let cat = w.place(Some(at), (0.0, 0.0, 0.0), None);
                    parts.push(
                        w.add(format!("IFCCOVERING({},$,'Stair Finish',$,$,#{cat},#{shape},$,.FLOORING.)", w.guid(STAIR_COVERS, id))),
                    );
                }
                // What every IFC reader looks for on a stair (Pset_StairCommon) and on each flight (Pset_StairFlightCommon),
                // and its flights' lengths.
                let len = |w: &mut Step, n: &str, v: f64| w.typed_property(n, "IFCPOSITIVELENGTHMEASURE", &real(v.max(0.001)));
                let count = |w: &mut Step, n: &str, v: u32| w.typed_property(n, "IFCCOUNTMEASURE", &v.to_string());
                let walk = match held.walk_line {
                    crate::codes::WalkLine::Centre => st.width / 2.0,
                    crate::codes::WalkLine::NarrowSide => held.walk_line_offset.min(st.width),
                };
                let mut common = vec![
                    count(&mut w, "NumberOfRiser", risers),
                    count(&mut w, "NumberOfTreads", risers.saturating_sub(1)),
                    len(&mut w, "RiserHeight", riser),
                    len(&mut w, "TreadLength", st.tread),
                    w.typed_property("NosingLength", "IFCLENGTHMEASURE", &real(nosing)),
                    len(&mut w, "WalkingLineOffset", walk),
                    len(&mut w, "RequiredHeadroom", held.headroom),
                    w.typed_property("IsExternal", "IFCBOOLEAN", ".F."),
                ];
                if waist > 0.0 {
                    common.push(len(&mut w, "WaistThickness", waist));
                }
                if !st.type_name.is_empty() {
                    common.push(w.add(format!("IFCPROPERTYSINGLEVALUE('Reference',$,IFCIDENTIFIER({}),$)", s(&st.type_name))));
                }
                // Written once with the rest of its `Pset_StairCommon` (its phase's `Status`), as every element's common set is.
                w.common.entry(id).or_insert((ent, "Pset_StairCommon", Vec::new())).2.extend(common);
                for (f, n, each, going, length, key) in flights {
                    let mut props = vec![
                        count(&mut w, "NumberOfRiser", n),
                        count(&mut w, "NumberOfTreads", n.saturating_sub(1)),
                        len(&mut w, "RiserHeight", each),
                        len(&mut w, "TreadLength", going),
                        w.typed_property("NosingLength", "IFCLENGTHMEASURE", &real(nosing)),
                        len(&mut w, "WalkingLineOffset", walk),
                        len(&mut w, "Headroom", held.headroom),
                    ];
                    if waist > 0.0 {
                        props.push(len(&mut w, "WaistThickness", waist));
                    }
                    w.define(f, "Pset_StairFlightCommon", &props, (FLIGHT_PSET, FLIGHT_PSET_DEFINES), key);
                    w.quantities(f, "Qto_StairFlightBaseQuantities", &[("Length", "LENGTH", length)], key);
                }
                // Its own: the stair as OpenArchiStudio holds it and its type, for an import to make it again.
                let mut own = serde_json::to_value(st).unwrap_or_default();
                if let Some(o) = own.as_object_mut() {
                    o.remove("level");
                    o.remove("top_level");
                }
                let mut props = vec![
                    w.text_property("Definition", Some("The stair as OpenArchiStudio holds it, as JSON"), &own.to_string()),
                    w.typed_property("Level Elevation", "IFCLENGTHMEASURE", &real(base)),
                ];
                if let Some(top) = st.top_level {
                    props.push(w.typed_property("Top Level Elevation", "IFCLENGTHMEASURE", &real(m.elevation(top))));
                }
                if let Some(t) = kind {
                    props.push(w.text_property(
                        "Type",
                        Some("Its stair type as OpenArchiStudio holds it, as JSON"),
                        &serde_json::to_string(t).unwrap_or_default(),
                    ));
                }
                w.define(ent, STAIR, &props, (STAIR_OWN, STAIR_OWN_DEFINES), id);
                // Its structure's material.
                if let Some(name) = kind.map(|t| t.material.clone()).filter(|n| !n.is_empty()) {
                    let mat = w.material(m, &name);
                    w.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,(#{ent}),#{mat})", w.guid(STAIR_MATERIALS, id)));
                }
                wholes.insert(id, (ent, at, base, parts));
            }
            Element::Ramp(r) => {
                let Some(&(_, storey)) = storeys.get(&r.level) else { continue };
                let (base, l) = (m.elevation(r.level), stairs::ramp(m, r));
                let at = w.place(Some(storey), (0.0, 0.0, 0.0), None);
                let shape = w.finished(m, id, at, &[], None).unwrap_or_default();
                let ent =
                    w.add(format!("IFCRAMP({},$,'Ramp',$,$,#{at},{shape},'{id}',{})", w.guid(ELEMENT, id), shape_of(&r.landings, "RAMP")));
                contained.entry(r.level).or_default().push(ent);
                products.insert(id, ent);
                // Its flights, each solid from the floor up to its slope, as in 3D; its landings.
                let mut parts = Vec::new();
                if m.solid_target(id) {
                    wholes.insert(id, (ent, at, base, parts));
                    continue;
                }
                for (i, run) in l.runs.iter().enumerate() {
                    let g = run.u * ((run.z.1 - run.z.0) / run.length.max(1e-9));
                    let top = walls::Plane { z: run.z.0 - g.dot(run.start), g };
                    let brep = w.prism(&run.ring(), &walls::Plane::flat(base), &top, base);
                    let shape = w.solid(&[brep], &[]);
                    let fat = w.place(Some(at), (0.0, 0.0, 0.0), None);
                    parts.push(
                        w.add(format!("IFCRAMPFLIGHT({},$,'Flight',$,$,#{fat},#{shape},$,.STRAIGHT.)", w.guid(FLIGHT, w.part(id, i)))),
                    );
                }
                parts.extend(w.landings(&l, at, base, id, "STRAIGHT"));
                wholes.insert(id, (ent, at, base, parts));
            }
            // On a stair or a ramp, it's one of its parts; see below.
            // A room separation line: a virtual element along its line, which bounds spaces and is nothing else.
            Element::RoomSeparator(rs) => {
                let Some(&(_, storey)) = storeys.get(&rs.level) else { continue };
                let at = w.place(Some(storey), (0.0, 0.0, 0.0), None);
                let (a, b) = (w.point(rs.start), w.point(rs.end));
                let line = w.add(format!("IFCPOLYLINE((#{a},#{b}))"));
                let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{axis},'Axis','Curve2D',(#{line}))"));
                let shape = w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"));
                // IFC4.3's says what it is: a boundary.
                let kind = if w.schema == Schema::Ifc4x3 { ",.BOUNDARY." } else { "" };
                let ent = w.add(format!(
                    "IFCVIRTUALELEMENT({},$,'Room Separation Line',$,'{SEPARATION}',#{at},#{shape},'{id}'{kind})",
                    w.guid(ELEMENT, id)
                ));
                contained.entry(rs.level).or_default().push(ent);
                products.insert(id, ent);
            }
            // A reinforcing bar: a disk swept along each straight piece of its path (a sweep round a sharp corner is no solid
            // IfcOpenShell builds), in the steel it is of.
            Element::Rebar(rb) => {
                let Some(&(_, storey)) = storeys.get(&rb.level) else { continue };
                let at = w.place(Some(storey), (0.0, 0.0, 0.0), None);
                let shape = w.shape_or(m, id, at, &[], |w| {
                    let pts: Vec<u64> = rb
                        .path
                        .iter()
                        .map(|q| w.add(format!("IFCCARTESIANPOINT(({},{},{}))", real(q[0]), real(q[1]), real(q[2]))))
                        .collect();
                    let radius = real(rb.diameter / 2.0);
                    let mut disks = Vec::new();
                    for (piece, ends) in pts.windows(2).zip(rb.path.windows(2)) {
                        if let ([a, b], [p, q]) = (piece, ends)
                            && crate::rebar::length(&[*p, *q]) > crate::model::TOL
                        {
                            let line = w.add(format!("IFCPOLYLINE((#{a},#{b}))"));
                            // IFC2x3 requires where the sweep starts and ends: the whole of its one segment, 0 to 1.
                            let ends = if w.schema == Schema::Ifc2x3 { "0.,1." } else { "$,$" };
                            disks.push(w.add(format!("IFCSWEPTDISKSOLID(#{line},{radius},$,{ends})")));
                        }
                    }
                    let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{},'Body','AdvancedSweptSolid',({}))", w.body, refs(&disks)));
                    w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"))
                });
                let area = std::f64::consts::PI * rb.diameter * rb.diameter / 4.0;
                let ent = w.add(format!(
                    "IFCREINFORCINGBAR({},$,{},$,$,#{at},{shape},'{id}',{},{},{},{},.NOTDEFINED.,.PLAIN.)",
                    w.guid(ELEMENT, id),
                    s(&format!("Bar {}", rb.diameter)),
                    s(&rb.grade),
                    real(rb.diameter),
                    // In the file's square metres, to twelve places: a bar's section is a ten-thousandth of one.
                    ratio(area / 1e6),
                    real(crate::rebar::length(&rb.path))
                ));
                bars.push((rb.level, rb.host.and_then(|h| m.elements.id(h)), ent));
                products.insert(id, ent);
            }
            Element::Railing(rl) if rl.host.is_none() => {
                let Some(&(_, storey)) = storeys.get(&rl.level) else { continue };
                let ent = w.railing(m, id, rl, storey, m.elevation(rl.level), axis);
                contained.entry(rl.level).or_default().push(ent);
                products.insert(id, ent);
            }
            Element::Roof(r) => {
                let Some(&(_, storey)) = storeys.get(&r.level) else { continue };
                let at = w.place(Some(storey), (0.0, 0.0, 0.0), None);
                // A shaped one is one closed faceted Brep, as a shaped floor is; any other a shell round each piece.
                let shape = w.shape_or(m, id, at, &[], |w| {
                    let breps: Vec<u64> = match m.roof_solid(r) {
                        Some(solid) => vec![w.polyhedron(&solid, m.elevation(r.level))],
                        None if !r.pivot_offsets.is_empty() => m
                            .roof_body(id, r)
                            .into_iter()
                            .map(|(ring, bottom, top)| w.prism(&ring, &bottom, &top, m.elevation(r.level)))
                            .collect(),
                        None => m.roof_slabs(r).iter().map(|(face, rise)| w.brep(face, m.elevation(r.level), *rise)).collect(),
                    };
                    w.solid(&breps, &[])
                });
                let kind = match (&r.extrusion, r.slope == 0.0, r.gable || !r.gables.is_empty()) {
                    (Some(x), ..) => [".SHED_ROOF.", ".GABLE_ROOF."].get(x.profile.len().saturating_sub(2)).unwrap_or(&".FREEFORM."),
                    (None, true, _) => ".FLAT_ROOF.",
                    (None, false, true) => ".GABLE_ROOF.",
                    (None, false, false) => ".HIP_ROOF.",
                };
                let ent = w.add(format!(
                    "IFCROOF({},$,{},$,{},#{at},{shape},'{id}',{kind})",
                    w.guid(ELEMENT, id),
                    s(&r.type_name),
                    s(&r.type_name)
                ));
                contained.entry(r.level).or_default().push(ent);
                products.insert(id, ent);
                // Its type is flat only where the roof is (the test its own kind takes above), else NOTDEFINED.
                let flat = r.extrusion.is_none() && r.slope == 0.0;
                w.typed("IFCROOFTYPE", if flat { ".FLAT_ROOF." } else { ".NOTDEFINED." }, &r.type_name, ent);
                hosts.insert(id, (ent, at, m.elevation(r.level)));
                // Framed, its members are its parts, each placed in its slope's frame in the roof's own placement (at the plan's
                // origin and axes), none in a placement of its own that would place no product (IFC2x3 holds each to one); it
                // keeps its own body, the whole roof. IFC2x3's IfcRoof may be decomposed only when it has no body of its own,
                // so there they stand in its storey instead.
                if !m.solid_target(id)
                    && m.roof_framing(r).is_some()
                    && let Ok(Some(framing)) = crate::framing::roof::roof(m, id)
                {
                    let members = w.members(m, id, &framing, at, m.elevation(r.level));
                    if w.schema == Schema::Ifc2x3 {
                        contained.entry(r.level).or_default().extend(members);
                    } else {
                        framed.push((id, members));
                    }
                }
                // Gross follows the actual planes with authored openings filled; courtyards and joins remain.
                // Net follows the same roof geometry used for export, less its openings and intersecting shafts.
                // A roof whose faces can't be found (a gable edge its footprint doesn't have) has no area to say: none is written.
                if let Some(q) = m.quantities(id) {
                    // ProjectedArea stays the gross plan of the schema: its openings are filled, as GrossArea fills them.
                    let mut gross_roof = r.clone();
                    gross_roof.openings.clear();
                    let projected: f64 = m.roof_faces(&gross_roof).map_or(0.0, |faces| {
                        faces
                            .iter()
                            .map(|(loops, _)| {
                                let Some((outer, holes)) = loops.split_first() else { return 0.0 };
                                geom::area(outer).abs() - holes.iter().map(|h| geom::area(h).abs()).sum::<f64>()
                            })
                            .sum()
                    });
                    let gross = q.areas.net + q.areas.openings;
                    let values = [
                        ("GrossArea", "AREA", gross / 1e6),
                        ("NetArea", "AREA", q.areas.net / 1e6),
                        ("ProjectedArea", "AREA", projected / 1e6),
                    ];
                    w.quantities(ent, "Qto_RoofBaseQuantities", &values, id);
                }
            }
            _ => {}
        }
    }
    // Railings along stairs and ramps join their parts; each stair and ramp is the sum of its parts.
    for (&id, e) in &m.elements {
        if let Element::Railing(rl) = e
            && let Some((_, at, base, _)) = rl.host.and_then(|h| wholes.get(&m.elements.id(h)?)).cloned()
        {
            let ent = w.railing(m, id, rl, at, base, axis);
            products.insert(id, ent);
            if let Some(host) = rl.host.and_then(|h| m.elements.id(h)) {
                if m.solid_target(host) {
                    contained.entry(rl.level).or_default().push(ent);
                } else if let Some((_, _, _, parts)) = wholes.get_mut(&host) {
                    parts.push(ent);
                }
            }
        }
    }
    for (id, (ent, _, _, parts)) in &wholes {
        if parts.is_empty() {
            continue;
        }
        w.add(format!("IFCRELAGGREGATES({},$,$,$,#{ent},({}))", w.guid(PARTS, *id), refs(parts)));
    }
    // A bar is a part of the element it reinforces; one with none, or whose host isn't written, is in its level. A framed
    // wall's, floor's or roof's members are its parts with them.
    let mut reinforced: BTreeMap<Id, Vec<u64>> = framed.into_iter().collect();
    // A materialized framing member is part of what it frames, where that host is written.
    for (id, e) in &m.elements {
        let Element::FramingMember(mb) = e else { continue };
        let (Some(host), Some(&ent)) = (mb.host.and_then(|h| m.elements.id(h)), products.get(id)) else { continue };
        if products.contains_key(&host) {
            reinforced.entry(host).or_default().push(ent);
        }
    }
    for (level, host, ent) in bars {
        match host.filter(|h| products.contains_key(h)) {
            Some(h) => reinforced.entry(h).or_default().push(ent),
            None => contained.entry(level).or_default().push(ent),
        }
    }
    for (host, parts) in &reinforced {
        if let Some(ent) = products.get(host) {
            w.add(format!("IFCRELAGGREGATES({},$,$,$,#{ent},({}))", w.guid(PARTS, *host), refs(parts)));
        }
    }
    // A shaft voids each floor, ceiling and roof it passes through: an opening in each, its
    // outline swept up the shaft's whole height.
    for (&host, &(ent, at, z)) in &hosts {
        let slabs = match m.elements.get(host) {
            Some(Element::Floor(f)) => m.floor_slabs(f),
            Some(Element::Ceiling(c)) => m.ceiling_slabs(c),
            Some(Element::Roof(r)) => m.roof_slabs(r),
            _ => Vec::new(),
        };
        let mut shafts: Vec<Id> = slabs.iter().flat_map(|(face, rise)| m.less_shafts(face, *rise).1).collect();
        shafts.sort_unstable();
        shafts.dedup();
        for id in shafts {
            let Some(Element::Shaft(sh)) = m.elements.get(id) else { continue };
            let (bottom, top) = m.span(sh.level, sh.base_offset, sh.top_level, sh.height);
            let key = mix(id) ^ host;
            let o_at = w.place(Some(at), (0.0, 0.0, bottom - z), None);
            let profile = w.profile(&sh.boundary, &[]);
            let shape = w.extrusions(&[(profile, 0., top - bottom)], &[], None, solids::opening_role(m, host));
            let opening = w.add(format!("IFCOPENINGELEMENT({},$,'Shaft',$,$,#{o_at},#{shape},'{id}',.OPENING.)", w.guid(SHAFT, key)));
            w.add(format!("IFCRELVOIDSELEMENT({},$,$,$,#{ent},#{opening})", w.guid(SHAFT_VOIDS, key)));
        }
    }
    // What is on a face of a floor, a ceiling, a roof or a wall cuts it with its own voids where they reach it (T16b): an
    // opening for each such component, its body those voids as closed face sets, in its host's frame.
    for (&host, e) in &m.elements {
        let frame: Box<dyn Fn(P3) -> P3> = match e {
            Element::Floor(_) | Element::Ceiling(_) | Element::Roof(_) if hosts.contains_key(&host) => {
                let z = hosts.get(&host).map_or(0.0, |h| h.2);
                Box::new(move |p: P3| [p[0], p[1], p[2] - z])
            }
            Element::Wall(wl) if placed.contains_key(&host) => {
                let (start, u, base) = (wl.start, wl.axis().tangent(0.0), m.own_base(wl));
                Box::new(move |p: P3| {
                    let d = P2(p[0], p[1]) - start;
                    [d.dot(u), d.dot(u.perp()), p[2] - base]
                })
            }
            _ => continue,
        };
        let Some((ent, at)) = hosts.get(&host).map(|h| (h.0, h.1)).or_else(|| placed.get(&host).copied()) else { continue };
        for (by, voids) in crate::view3d::reaching_voids(m, host) {
            let items: Vec<u64> = voids.iter().map(|v| w.faceset(&v.iter().map(|t| t.map(&frame)).collect::<Vec<_>>())).collect();
            let role = solids::opening_role(m, host);
            let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{},'{role}',{},({}))", w.body, w.meshed(), refs(&items)));
            let shape = w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"));
            let o_at = w.place(Some(at), (0.0, 0.0, 0.0), None);
            let key = mix(by) ^ host;
            let opening =
                w.add(format!("IFCOPENINGELEMENT({},$,'Opening',$,$,#{o_at},#{shape},'{by}',.OPENING.)", w.guid(FACE_OPENING, key)));
            w.add(format!("IFCRELVOIDSELEMENT({},$,$,$,#{ent},#{opening})", w.guid(FACE_VOIDS, key)));
            if matches!(e, Element::Roof(_))
                && skylights.contains(&by)
                && let Some(fill) = products.get(&by)
            {
                w.add(format!("IFCRELFILLSELEMENT({},$,$,$,#{opening},#{fill})", w.guid(FILLS, by)));
            }
        }
    }
    let mut unfilled = BTreeSet::new();
    for (&id, e) in &m.elements {
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        let (Some(t), Some(wl), Some(&(wall, wall_at))) =
            (m.opening_type(e), m.wall(o.host), m.elements.id(o.host).and_then(|h| placed.get(&h)))
        else {
            continue;
        };
        // From its jamb toward the wall's start, square to the wall at its middle, in the wall's frame.
        // Its opening's middle and bottom are its object's datums' (`Model::opening_middle`), its forms drawn about them; across
        // the wall they stand off its middle as its object's origin says.
        let axis = wl.axis();
        let ((middle, sill), across) = (m.opening_middle(o), -m.opening_origin(o)[1] + 0.0);
        let (u, way) = (axis.tangent(0.0), axis.tangent(middle));
        let jamb = axis.at(middle, walls::centre(m, wl)) - way * (t.width / 2.0) - wl.start;
        let at = w.place(Some(wall_at), (jamb.dot(u), jamb.dot(u.perp()), sill), Some(P2(way.dot(u), way.dot(u.perp()))));
        // The hole reaches 10 mm past both faces so it cuts cleanly; through a curved wall, past its bow too.
        let bow = axis.radius().map_or(0.0, |r| {
            let inner = r - m.thickness(wl) / 2.0 - walls::centre(m, wl).abs();
            if inner > t.width / 2.0 { inner - (inner * inner - t.width * t.width / 4.0).sqrt() } else { t.width }
        });
        // Of an object whose voids cut the wall, those voids, closed face sets standing at the middle of the opening as its
        // forms do; else the rectangle of its width and height.
        // In a slanted wall they lean with it from its base, where `at` stands, so they cut it whichever way the opening stands.
        let rate = m.host_lean(o);
        let voids: Vec<Vec<[P3; 3]>> = m
            .opening_voids_local(e)
            .into_iter()
            .map(|v| v.iter().map(|t| t.map(|p| [p[0], p[1] + rate * (sill + p[2]), p[2]])).collect())
            .collect();
        // Through a slanted wall, as deep again as it leans over the opening's height, either way, so it cuts all of it.
        let lean = rate.abs() * (2.0 * (o.sill.abs() + t.height));
        let (thick, _) = walls::faces_at(m, wl, Some(m.own_base(wl)));
        let thick = (thick - walls::faces_at(m, wl, Some(m.own_base(wl))).1).max(m.thickness(wl));
        let cut = m.elements.id(o.host).is_some_and(|host| precut.contains(&host));
        let role = if cut { "Reference" } else { m.elements.id(o.host).map_or("Body", |host| solids::opening_role(m, host)) };
        let (opening_at, shape) = if voids.is_empty() {
            let profile = w.rectangle(P2(t.width / 2.0, 0.0), P2(t.width, thick + 20.0 + 2.0 * bow + 2.0 * lean));
            (at, w.extrusions(&[(profile, 0., t.height)], &[], None, role))
        } else {
            let items: Vec<u64> = voids.iter().map(|v| w.faceset(v)).collect();
            let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{},'{role}',{},({}))", w.body, w.meshed(), refs(&items)));
            (w.place(Some(at), (t.width / 2.0, across, 0.0), None), w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))")))
        };
        // A hosted object can model just a cut. Its identity belongs to the opening itself.
        // Ordinary project types have no local object, and still get their standard panel.
        let local = m.opening_local(e);
        let cut_only = !voids.is_empty() && local.as_ref().is_some_and(|(pieces, _)| pieces.is_empty()) && !m.solid_target(id);
        let (key, tag) = if cut_only { (ELEMENT, s(&o.mark)) } else { (OPENING, "$".into()) };
        // A cut entering just one of the two parallel wall faces is a recess.
        // Measure the actual void, including reflections and the object's own origin.
        let mut kind = ".OPENING.";
        if cut_only && wl.arc == 0. && wl.slant == 0. && wl.plan_profile.is_empty() {
            let half = thick / 2.;
            let (lo, hi) = voids
                .iter()
                .flatten()
                .flatten()
                .map(|p| p[1] + across)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), y| (lo.min(y), hi.max(y)));
            if (lo <= -half && hi > -half && hi < half - 0.001) || (hi >= half && lo < half && lo > -half + 0.001) {
                kind = ".RECESS.";
            }
        }
        let opening = w.add(format!("IFCOPENINGELEMENT({},$,'Opening',$,$,#{opening_at},#{shape},{tag},{kind})", w.guid(key, id)));
        w.add(format!("IFCRELVOIDSELEMENT({},$,$,$,#{wall},#{opening})", w.guid(VOIDS, id)));
        if cut_only {
            unfilled.insert(id);
            products.insert(id, opening);
            continue;
        }
        // The door or window itself: a 50 mm panel centred in the wall; of an object, its forms as a component's are,
        // face sets in their materials' colours, standing at the middle of the opening.
        // In a slanted wall, across it where the wall has leant to: a slanted one at each height, a vertical one halfway up.
        let leaning = |p: P3| {
            let up = if o.slanted { p[2] } else { t.height / 2.0 };
            [p[0], p[1] + rate * (sill + up), p[2]]
        };
        let mut made_of: Vec<u64> = Vec::new();
        let mut boards = if cut { crate::surround::sills(m, e) } else { Vec::new() };
        // The sills are world solids. Put them into the same local axes as the filling.
        let (dx, dy) = if local.is_some() { (0.0, across) } else { (-t.width / 2.0, o.frame_offset) };
        let origin = axis.at(middle + dx, walls::centre(m, wl) + dy);
        for p in boards.iter_mut().flat_map(|b| b.tris.iter_mut().flatten()) {
            let q = P2(p[0], p[1]) - origin;
            *p = [q.dot(way), q.dot(way.perp()), p[2] - m.own_base(wl) - sill];
        }
        let (fill_at, shape) = match local {
            Some((mut pieces, _)) => {
                for p in pieces.iter_mut().flat_map(|piece| piece.tris.iter_mut().flatten()) {
                    *p = leaning(*p);
                }
                pieces.extend(boards);
                let fill_at = w.place(Some(at), (t.width / 2.0, across, 0.0), None);
                (fill_at, w.object_shape(m, id, fill_at, &pieces, &mut made_of))
            }
            None => {
                let fill_at = w.place(Some(at), (0.0, o.frame_offset, 0.0), None);
                let shape = w.shape_or(m, id, fill_at, &[], |w| {
                    if rate != 0.0 || !boards.is_empty() {
                        let ring = |z: f64| {
                            [[0.0, -25.0], [t.width, -25.0], [t.width, 25.0], [0.0, 25.0]].map(|[x, y]| leaning([x, y, z])).to_vec()
                        };
                        let set = w.faceset(&walls::slant::closed(ring(0.0), ring(t.height)));
                        let mut items = vec![set];
                        for board in boards {
                            let item = w.faceset(&board.tris);
                            if !board.material.is_empty() {
                                let (mat, style) = w.material_style(m, &board.material);
                                if let Some(style) = style {
                                    w.add(format!("IFCSTYLEDITEM(#{item},(#{style}),$)"));
                                }
                                if !made_of.contains(&mat) {
                                    made_of.push(mat);
                                }
                            }
                            items.push(item);
                        }
                        w.tessellated(&items)
                    } else {
                        let profile = w.rectangle(P2(t.width / 2.0, 0.0), P2(t.width, 50.0));
                        w.body(profile, 0.0, t.height, &[])
                    }
                });
                (fill_at, shape)
            }
        };
        let (h, wd) = (real(t.height), real(t.width));
        // Named `Object:Type` as Revit names them; a project's own type, by its name.
        let label = o.object.as_ref().map_or_else(|| o.type_name.clone(), |f| format!("{f}:{}", o.type_name));
        let name = s(&label);
        let user_operation = t.operation.and_then(Operation::ifc_door_user).map_or_else(|| "$".into(), s);
        // How it opens, as its object or its type says; a door that says nothing swings.
        let ent = if matches!(e, Element::Door(_)) {
            let operation = Operation::ifc_door(t.operation, o.flip_hand);
            w.add(format!(
                "IFCDOOR({},$,{name},$,{name},#{fill_at},{shape},{},{h},{wd},.DOOR.,{operation},{user_operation})",
                w.guid(ELEMENT, id),
                s(&o.mark)
            ))
        } else {
            let partitioning = Operation::ifc_window_partitioning(t.operation);
            w.add(format!(
                "IFCWINDOW({},$,{name},$,{name},#{fill_at},{shape},{},{h},{wd},.WINDOW.,{partitioning},$)",
                w.guid(ELEMENT, id),
                s(&o.mark)
            ))
        };
        // Its type object: after its PredefinedType, the operation (a door's) or partitioning (a window's) its type has, that
        // the occurrence's own sizes take precedence over the type's, and the custom operation where IFC has no enum.
        let (class, predefined, how) = if matches!(e, Element::Door(_)) {
            ("IFCDOORTYPE", ".DOOR.", Operation::ifc_door(t.operation, false))
        } else {
            ("IFCWINDOWTYPE", ".WINDOW.", Operation::ifc_window_partitioning(t.operation))
        };
        let user_operation = if matches!(e, Element::Door(_)) { user_operation } else { "$".into() };
        w.typed_with(class, "", predefined, &format!(",{how},.T.,{user_operation}"), &label, ent);
        w.add(format!("IFCRELFILLSELEMENT({},$,$,$,#{opening},#{ent})", w.guid(FILLS, id)));
        let qto = if matches!(e, Element::Door(_)) { "Qto_DoorBaseQuantities" } else { "Qto_WindowBaseQuantities" };
        let values = [
            ("Width", "LENGTH", t.width),
            ("Height", "LENGTH", t.height),
            ("Perimeter", "LENGTH", 2.0 * (t.width + t.height)),
            ("Area", "AREA", t.width * t.height / 1e6),
        ];
        w.quantities(ent, qto, &values, id);
        // What an object's door or window is made of: its material, or the set of them.
        let relating = match made_of.as_slice() {
            [] => None,
            [one] => Some(*one),
            many => Some(w.made_of(&s(&o.type_name), many)),
        };
        if let Some(r) = relating {
            w.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,(#{ent}),#{r})", w.guid(COMPONENT_MATERIALS, id)));
        }
        contained.entry(wl.level).or_default().push(ent);
        products.insert(id, ent);
    }
    // Compound types' layers: a layer set for each type used, each layer's material once, with its
    // colour for viewers to shade it in; for each wall type and line its walls stand on, the set's
    // use, from their exterior faces in.
    let layer_set = |w: &mut Step, name: &str, layers: &[Layer]| -> u64 {
        let mut ids = Vec::new();
        for l in layers {
            let material = match l.material.trim() {
                "" => "$".to_string(),
                named => format!("#{}", w.material(m, named)),
            };
            let category = match l.function {
                Function::Structure => "'LoadBearing'",
                Function::Thermal => "'Insulation'",
                Function::Finish => "'Finish'",
                Function::Substrate => "'Substrate'",
                Function::Membrane => "'Membrane'",
            };
            // The variable layer (MOD-16) says so in its description: IFC has no word of its own for a layer that tapers.
            let description = if l.variable { "'Variable'" } else { "$" };
            ids.push(w.add(format!("IFCMATERIALLAYER({material},{},$,$,{description},{category},$)", real(l.thickness))));
        }
        w.add(format!("IFCMATERIALLAYERSET(({}),{},$)", refs(&ids), s(name)))
    };
    let mut sets: BTreeMap<&str, u64> = BTreeMap::new();
    let used: BTreeSet<&str> = placed.keys().filter_map(|id| m.wall(*id)).map(|wl| wl.type_name.as_str()).collect();
    for (name, t) in m.types.wall.iter().filter(|(name, t)| !t.layers.is_empty() && used.contains(name.as_str())) {
        sets.insert(name, layer_set(&mut w, name, &t.layers));
    }
    // A compound floor's set, from its top down, for each type and how high its top is over its
    // level; a roof's or a ceiling's set as it is.
    let mut slab_uses: BTreeMap<(&str, &str, String), Vec<u64>> = BTreeMap::new();
    for (&id, &(ent, ..)) in &hosts {
        let (cat, name, offset) = match m.elements.get(id) {
            Some(Element::Floor(f)) => (
                "floor",
                f.type_name.as_str(),
                real(m.floor_top(f).at(f.boundary.first().copied().unwrap_or_default()) - m.elevation(f.level)),
            ),
            Some(Element::Roof(r)) => ("roof", r.type_name.as_str(), String::new()),
            Some(Element::Ceiling(c)) => ("ceiling", c.type_name.as_str(), String::new()),
            _ => continue,
        };
        if !m.type_layers(cat, name).is_empty() {
            slab_uses.entry((cat, name, offset)).or_default().push(ent);
        }
    }
    let mut slab_sets: BTreeMap<(&str, &str), u64> = BTreeMap::new();
    for (k, ((cat, name, offset), ents)) in slab_uses.into_iter().enumerate() {
        let set = match slab_sets.get(&(cat, name)) {
            Some(set) => *set,
            None => {
                let set = layer_set(&mut w, name, m.type_layers(cat, name));
                slab_sets.insert((cat, name), set);
                set
            }
        };
        let relating = if cat == "floor" { w.add(format!("IFCMATERIALLAYERSETUSAGE(#{set},.AXIS3.,.NEGATIVE.,{offset},$)")) } else { set };
        w.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,({}),#{relating})", w.guid(SLAB_MATERIALS, k as u64), refs(&ents)));
    }
    let mut uses: BTreeMap<(&str, String), Vec<u64>> = BTreeMap::new();
    for (id, (ent, _)) in &placed {
        if let Some(wl) = m.wall(*id).filter(|wl| sets.contains_key(wl.type_name.as_str())) {
            uses.entry((wl.type_name.as_str(), real(walls::faces(m, wl).0))).or_default().push(*ent);
        }
    }
    for (k, ((name, offset), ents)) in uses.into_iter().enumerate() {
        let Some(set) = sets.get(name) else { continue };
        let usage = w.add(format!("IFCMATERIALLAYERSETUSAGE(#{set},.AXIS2.,.NEGATIVE.,{offset},$)"));
        w.add(format!("IFCRELASSOCIATESMATERIAL({},$,$,$,({}),#{usage})", w.guid(MATERIALS, k as u64), refs(&ents)));
    }
    // A system is an IfcSystem its runs are assigned to; its GlobalIds follow its name, so they stay when another is added.
    for (name, members) in &systems {
        let key = key_of(name);
        let system = w.add(format!("IFCSYSTEM({},$,{},$,$)", w.guid(SYSTEMS, key), s(name)));
        w.add(format!("IFCRELASSIGNSTOGROUP({},$,$,$,({}),$,#{system})", w.guid(SYSTEM_MEMBERS, key), refs(members)));
    }
    // A distribution system is an IfcDistributionSystem, electrical, its boards assigned to it and the building it serves.
    let mut distribution_entity: BTreeMap<&str, u64> = BTreeMap::new();
    for (name, members) in &distribution {
        let key = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        let system = w.add(format!("IFCDISTRIBUTIONSYSTEM({},$,{},$,$,$,.ELECTRICAL.)", w.guid(DISTRIBUTION, key), s(name)));
        distribution_entity.insert(name, system);
        w.add(format!("IFCRELASSIGNSTOGROUP({},$,$,$,({}),$,#{system})", w.guid(DISTRIBUTION_MEMBERS, key), refs(members)));
        w.add(format!("IFCRELSERVICESBUILDINGS({},$,$,$,#{system},(#{building}))", w.guid(DISTRIBUTION_SERVES, key)));
    }
    // A circuit is an IfcDistributionCircuit in the system of its board: its devices assigned to it with its breaker (an
    // IfcProtectiveDevice, which has no place of its own), and the rest of what it holds in a property set of OpenArchiStudio's.
    for (&id, e) in m.elements.iter() {
        let Element::Circuit(c) = e else { continue };
        let Some(board) = m.elements.id(c.panel) else { continue };
        let name = if c.name.trim().is_empty() { format!("Circuit {}", c.number) } else { c.name.clone() };
        let circuit = w.add(format!("IFCDISTRIBUTIONCIRCUIT({},$,{},$,$,$,.ELECTRICAL.)", w.guid(ELEMENT, id), s(&name)));
        let breaker = w.add(format!(
            "IFCPROTECTIVEDEVICE({},$,{},$,$,$,$,$,.CIRCUITBREAKER.)",
            w.guid(BREAKER, id),
            s(&format!("Breaker {}", c.number))
        ));
        let device = [
            w.add(format!("IFCPROPERTYSINGLEVALUE('NumberOfPoles',$,IFCINTEGER({}),$)", c.poles)),
            w.add(format!(
                "IFCPROPERTYSINGLEVALUE('{}',$,IFCELECTRICCURRENTMEASURE({}),$)",
                w.schema.device_ratings()[0],
                real(c.rating_a)
            )),
        ];
        w.define(breaker, "Pset_ElectricalDeviceCommon", &device, (BREAKER_PROPERTIES, BREAKER_DEFINES), id);
        let mut members: Vec<u64> = c.devices.iter().filter_map(|g| products.get(&m.elements.id(*g)?).copied()).collect();
        members.push(breaker);
        w.add(format!("IFCRELASSIGNSTOGROUP({},$,$,$,({}),$,#{circuit})", w.guid(CIRCUIT_MEMBERS, id), refs(&members)));
        let system = match m.elements.get(board) {
            Some(Element::Component(b)) => {
                b.panel.as_ref().and_then(|p| p.distribution.as_deref()).and_then(|d| distribution_entity.get(d))
            }
            _ => None,
        };
        if let Some(system) = system {
            w.add(format!("IFCRELAGGREGATES({},$,$,$,#{system},(#{circuit}))", w.guid(CIRCUIT_PARTS, id)));
        }
        let mut props = vec![
            w.add(format!("IFCPROPERTYSINGLEVALUE('Number',$,IFCINTEGER({}),$)", c.number)),
            w.add(format!("IFCPROPERTYSINGLEVALUE('Rating',$,IFCELECTRICCURRENTMEASURE({}),$)", real(c.rating_a))),
            w.add(format!("IFCPROPERTYSINGLEVALUE('Poles',$,IFCINTEGER({}),$)", c.poles)),
            w.add(format!("IFCPROPERTYSINGLEVALUE('DemandFactor',$,IFCREAL({}),$)", real(c.demand_factor))),
            w.text_property("Panel", Some("The GlobalId of the board it is on"), &compress(c.panel.as_u128())),
        ];
        if let Some(v) = &c.voltage {
            props.push(w.text_property("Voltage", None, v));
        }
        if !c.classification.is_empty() {
            props.push(w.text_property("Classification", None, &c.classification));
        }
        if let Some(wires) = c.wires.as_ref().and_then(|x| serde_json::to_string(x).ok()) {
            props.push(w.text_property("Wires", Some("JSON: the section of each conductor, mm², in a wire type of the project"), &wires));
        }
        w.define(circuit, CIRCUIT_SET, &props, (CIRCUIT_PROPERTIES, CIRCUIT_DEFINES), id);
    }
    for (level, (storey, _)) in &storeys {
        if let Some(items) = contained.get(level) {
            w.add(format!(
                "IFCRELCONTAINEDINSPATIALSTRUCTURE({},$,$,$,({}),#{storey})",
                w.guid(CONTAINS, m.elements.id(*level).unwrap_or_default()),
                refs(items)
            ));
        }
        if let Some(items) = spaces.get(level) {
            w.add(format!(
                "IFCRELAGGREGATES({},$,$,$,#{storey},({}))",
                w.guid(SPACES, m.elements.id(*level).unwrap_or_default()),
                refs(items)
            ));
        }
    }
    // Each element's values of the project's parameters: in the set its parameter names for its category, else a property set
    // of its own, `Project Parameters`; lengths in the file's millimetres. A classification's codes go as references: a table's
    // first (`classify`), then those of a parameter's own classification that no table wrote.
    let common_for = |id, e: &Element| if unfilled.contains(&id) { Some("Pset_OpeningElementCommon") } else { common_pset(m, e) };
    let by_tables = classify(&mut w, m, &products);
    let mut classified: BTreeMap<(&str, &str), Vec<u64>> = BTreeMap::new();
    for (&id, &ent) in &products {
        let Some(e) = m.elements.get(id) else { continue };
        let Some(params) = e.params() else { continue };
        let mut sets: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
        // A type parameter goes out on each element of the type: IFC has it where a reader of the element looks.
        let of_type = m.parameters.iter().filter(|(_, p)| p.scope == crate::model::Scope::Type).filter_map(|(n, p)| {
            let mine = p.categories.iter().any(|c| c == e.category());
            Some((n, mine.then(|| crate::parameters::value_of(m, e, n, p)).flatten()?))
        });
        for (name, v) in params.iter().chain(of_type) {
            // The project's parameters for its category: a component's object's values are its object's.
            let Some(p) = m.parameters.get(name).filter(|p| p.categories.iter().any(|c| c == e.category())) else { continue };
            if by_tables.contains(&(name.as_str(), ent)) {
                continue;
            }
            if p.classification.is_some() {
                if let Some(code) = v.as_str().filter(|c| !c.trim().is_empty()) {
                    classified.entry((name.as_str(), code)).or_default().push(ent);
                }
                continue;
            }
            let set = p.sets.get(e.category()).map_or(PARAMETERS, String::as_str);
            // A typed stair's `Reference` is its type's, written with it.
            let typed = matches!(e, Element::Stair(st) if !st.type_name.is_empty());
            if own_property(set, name) || (typed && set == "Pset_StairCommon" && name == "Reference") {
                continue;
            }
            let value = match (p.kind, v, v.as_f64()) {
                (ParameterKind::Text, Value::String(t), _) => format!("IFCTEXT({})", s(t)),
                (ParameterKind::Number, _, Some(x)) => format!("IFCREAL({})", real(x)),
                (ParameterKind::Length, _, Some(x)) => format!("IFCLENGTHMEASURE({})", real(x)),
                (ParameterKind::Integer, _, Some(x)) => format!("IFCINTEGER({})", x as i64),
                (ParameterKind::Area, _, Some(x)) => format!("IFCAREAMEASURE({})", real(x)),
                (ParameterKind::Volume, _, Some(x)) => format!("IFCVOLUMEMEASURE({})", real(x)),
                (ParameterKind::Angle, _, Some(x)) => format!("IFCPLANEANGLEMEASURE({})", real(x.to_radians())),
                (ParameterKind::YesNo, Value::Bool(b), _) => format!("IFCBOOLEAN({})", if *b { ".T." } else { ".F." }),
                _ => continue,
            };
            sets.entry(set).or_default().push(w.add(format!("IFCPROPERTYSINGLEVALUE({},$,{value},$)", s(name))));
        }
        let common = common_for(id, e);
        for (set, props) in sets {
            if set == PARAMETERS {
                w.define(ent, PARAMETERS, &props, (PROPERTIES, DEFINES), id);
            } else if let Some(c) = common.filter(|c| *c == set) {
                // The element's `Pset_*Common` is written once, with what the export says in it.
                w.common.entry(id).or_insert((ent, c, Vec::new())).2.extend(props);
            } else {
                w.sets.entry((ent, set.to_string())).or_insert((id, Vec::new())).1.extend(props);
            }
        }
    }
    // Each classification system the project's parameters hold codes of, an `IfcClassification`; each code in it a reference,
    // associated with the elements holding it.
    for ((name, code), ents) in &classified {
        let Some(c) = m.parameters.get(*name).and_then(|p| p.classification.as_ref()) else { continue };
        let system = w.classification(&c.system, c.edition.as_deref());
        let reference = w.add(format!("IFCCLASSIFICATIONREFERENCE($,{},$,#{system},$,$)", s(code)));
        let key = key_of(&format!("{name}\u{0}{code}"));
        w.add(format!("IFCRELASSOCIATESCLASSIFICATION({},$,$,$,({}),#{reference})", w.guid(CLASSIFIED, key), refs(ents)));
    }
    // A placed device's connector (the power one, else the first electrical one; a pipe's waits for IFC's ports): `Pset_ElectricalDeviceCommon`, with the poles, and for a power
    // connector the power factor and the voltage (IFC4's types: a ratio, and a bounded value with its set point), and `OpenArchiStudio_Connector` with what IFC has no property for.
    for (&id, &ent) in &products {
        let Some(Element::Component(cp)) = m.elements.get(id) else { continue };
        let Some(connectors) = m.objects.get(&cp.object).and_then(|f| f.connector_values(&cp.type_name, &cp.params).ok()) else {
            continue;
        };
        let Some(c) = connectors.iter().find(|c| c.kind == ConnectorKind::Power).or(connectors.iter().find(|c| c.kind.electrical())) else {
            continue;
        };
        let power = c.kind == ConnectorKind::Power;
        let mut device = vec![w.add(format!("IFCPROPERTYSINGLEVALUE('NumberOfPoles',$,IFCINTEGER({}),$)", c.poles))];
        if power {
            device.push(w.add(format!("IFCPROPERTYSINGLEVALUE('PowerFactor',$,IFCNORMALISEDRATIOMEASURE({}),$)", real(c.power_factor))));
            let voltage = w.schema.device_ratings()[1];
            device.push(w.add(format!("IFCPROPERTYBOUNDEDVALUE('{voltage}',$,$,$,$,IFCELECTRICVOLTAGEMEASURE({}))", real(c.voltage))));
        }
        w.define(ent, DEVICE_SET, &device, (DEVICE, DEVICE_DEFINES), id);
        let system = serde_json::to_value(c.system).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let mut own = vec![w.text_property("System", None, &system)];
        if !c.classification.is_empty() {
            own.push(w.text_property("Classification", None, &c.classification));
        }
        if power {
            own.push(w.add(format!("IFCPROPERTYSINGLEVALUE('LoadVA',$,IFCREAL({}),$)", real(c.load_va))));
            for (k, va) in c.load_va_by_phase.iter().enumerate() {
                own.push(w.add(format!("IFCPROPERTYSINGLEVALUE('LoadVAPhase{}',$,IFCREAL({}),$)", k + 1, real(*va))));
            }
        }
        w.define(ent, CONNECTOR_SET, &own, (CONNECTOR, CONNECTOR_DEFINES), id);
    }
    // A phased project's elements say what the work does to them, as IFC's `Status` (PEnum_ElementStatus) in their `Pset_*Common`: taken down in
    // any phase, DEMOLISH (TEMPORARY when made in that phase too); made in the first phase, EXISTING; else NEW. A door or a
    // window with no phase of its own follows its wall. A project with no phases says nothing: all of it is new work.
    if phasing::any(m) {
        for (&id, &ent) in &products {
            let Some(e) = m.elements.get(id) else { continue };
            let Some(pset) = common_for(id, e) else { continue };
            let curtain = matches!(e, Element::Wall(wl) if crate::curtain::pattern(m, wl).is_some());
            let pset = if curtain { "Pset_CurtainWallCommon" } else { pset };
            let Some(status) = ifc_status(m, e) else { continue };
            let p = w.add(format!("IFCPROPERTYENUMERATEDVALUE('Status',$,(IFCLABEL('{status}')),$)"));
            w.common.entry(id).or_insert((ent, pset, Vec::new())).2.push(p);
        }
    }
    for (id, (ent, pset, props)) in std::mem::take(&mut w.common) {
        w.define(ent, pset, &props, (COMMON, COMMON_DEFINES), id);
    }
    // The project parameters' values in sets of other programs': a set of each name an element.
    for ((ent, set), (id, props)) in std::mem::take(&mut w.sets) {
        let role = key_of(&set) | 1 << 63;
        w.define(ent, &set, &props, (role, role ^ 1), id);
    }
    w.write_types(m);
    w.write_classifications();
    // Each element's phase and design option, in a property set of its own. The first phase is no value in a
    // model; here an element holding another value names it as its `Phase Created` (said to be implied), for
    // another tool to read. A door or a window holds only what it says: one with no phase follows its wall.
    for (&id, &ent) in &products {
        let Some(e) = m.elements.get(id) else { continue };
        let Some(params) = e.params() else { continue };
        let held = |key: &str| params.get(key).and_then(Value::as_str);
        let [created, demolished, option] = [phasing::CREATED, phasing::DEMOLISHED, phasing::OPTION].map(held);
        if created.is_none() && demolished.is_none() && option.is_none() {
            continue;
        }
        let follows = matches!(e, Element::Door(_) | Element::Window(_));
        let first = m.phases.first().map(String::as_str).filter(|_| !follows);
        let props: Vec<u64> = [
            (phasing::CREATED, created.or(first), created.is_none().then_some(IMPLIED)),
            (phasing::DEMOLISHED, demolished, None),
            (phasing::OPTION, option, None),
        ]
        .into_iter()
        .filter_map(|(name, value, note)| Some(w.text_property(name, note, value?)))
        .collect();
        w.define(ent, PHASING, &props, (PHASED, PHASED_DEFINES), id);
    }
    // The project's phases, in order, when it uses any of it, with the phase filters, overrides and design option
    // sets that differ from what a project read from IFC starts with, as the JSON a project file holds them in. The
    // phases and filters a project in another language starts with are nothing it uses.
    // ponytail: JSON inside an IfcText, which only OpenArchiStudio reads; IfcComplexProperty records if another tool needs them.
    let changed = [
        (ui_msg!("Phase Filters"), !phasing::is_default_filters(&m.phase_filters), serde_json::to_string(&m.phase_filters)),
        ("Phase Overrides", !phasing::is_default_overrides(&m.phase_overrides), serde_json::to_string(&m.phase_overrides)),
        ("Design Option Sets", !m.option_sets.is_empty(), serde_json::to_string(&m.option_sets)),
    ];
    let own = (phasing::phases(m.language), phasing::filters(m.language));
    let used = phasing::any(m)
        || m.phases != own.0
        || m.phase_filters != own.1
        || !phasing::is_default_overrides(&m.phase_overrides)
        || !m.option_sets.is_empty();
    if used {
        let phases: Vec<String> = m.phases.iter().map(|p| format!("IFCTEXT({})", s(p))).collect();
        let mut props = vec![w.add(format!("IFCPROPERTYLISTVALUE('Phases',$,({}),$)", phases.join(",")))];
        for (name, _, json) in changed.into_iter().filter(|(_, changed, _)| *changed) {
            if let Ok(json) = json {
                props.push(w.text_property(name, None, &json));
            }
        }
        w.define(project, PHASING, &props, (PHASED, PHASED_DEFINES), 0);
    }

    // The components standing in each room, referenced in its space (IFC4's "also in"), after everything else, so the rest
    // of the file is as it was without them.
    if reference_rooms {
        for (room, items) in in_rooms {
            if let Some(space) = products.get(&room) {
                w.add(format!("IFCRELREFERENCEDINSPATIALSTRUCTURE({},$,$,$,({}),#{space})", w.guid(REFERENCED, room), refs(&items)));
            }
        }
    }

    let app = s(&format!("OpenArchiStudio {}", env!("CARGO_PKG_VERSION")));
    format!(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('ViewDefinition [{}]'),'2;1');\n\
         FILE_NAME({},'{}',(''),(''),{app},{app},'');\nFILE_SCHEMA(('{}'));\nENDSEC;\nDATA;\n{}ENDSEC;\nEND-ISO-10303-21;\n",
        schema.view(),
        s(&format!("{}.ifc", m.name)),
        utc(now),
        schema.name(),
        w.out
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::collections::BTreeSet;

    #[test]
    fn step_strings_escape_quotes_backslashes_and_other_scripts() {
        assert_eq!(s("it's"), "'it''s'");
        assert_eq!(s(r"a\b"), r"'a\\b'");
        assert_eq!(s("Área"), r"'\X2\00C1\X0\rea'");
        // Past the Basic Multilingual Plane, UCS-4: as IFC readers expect, not UTF-16's surrogates.
        assert_eq!(s("Tile 😀"), r"'Tile \X4\0001F600\X0\'");
        assert_eq!(s("x');#9=IFCWALL("), "'x'');#9=IFCWALL('", "a name can't end the string early");
    }

    #[test]
    fn reals_always_carry_a_decimal_point() {
        assert_eq!([real(1500.0), real(0.00001), real(-0.0), real(-200.5), real(f64::NAN)], ["1500.", "0.00001", "0.", "-200.5", "0."]);
    }

    #[test]
    fn ifc_unfilled_host_void_keeps_its_identity_beside_a_filled_window() {
        use serde_json::{from_value, json};
        let mut m = Model::new("Service openings");
        let wall = from_value(json!({
            "type":"Generic - 200mm", "level":m.guid(100000), "start":[0,0], "end":[7200,0], "height":3000
        }))
        .unwrap();
        let wall = m.insert(Element::Wall(wall));
        let host = m.guid(wall);
        let mut window = json!({
            "category":"window", "types":{"Base":{}},
            "parameters":[{"name":"Width","value":960},{"name":"Height","value":1100},{"name":"Sill Height","value":850}],
            "forms":[{"plane":"xz","void":true,"cuts":"host","profile":[[-480,0],[480,0],[480,1100],[-480,1100]],"from":-180,"to":180}],
            "symbols":[{"line":[[-480,0],[480,0]]}]
        });
        let mut recess = window.clone();
        recess["forms"][0]["from"] = json!(35);
        m.objects.insert("Shelf".into(), from_value(recess).unwrap());
        m.objects.insert("Passage".into(), from_value(window.clone()).unwrap());
        window["forms"].as_array_mut().unwrap().push(json!({
            "plane":"xz","profile":[[-480,0],[480,0],[480,1100],[-480,1100]],"from":-15,"to":15
        }));
        m.objects.insert("Pane".into(), from_value(window).unwrap());
        let place = |object, offset, mark| {
            Element::Window(
                from_value(json!({
                    "object":object, "variant":"Base", "host":host, "offset":offset, "sill":850, "mark":mark
                }))
                .unwrap(),
            )
        };
        let bare = m.insert(place("Passage", 1200, "V-1"));
        let niche = m.insert(place("Shelf", 2800, "V-2"));
        let pane = m.insert(place("Pane", 4200, "W-1"));
        let door = m.insert(Element::Door(from_value(json!({"variant":"Single 900 x 2100","host":host,"offset":5700})).unwrap()));
        let own = |id| compress(m.guid(id).as_u128());
        for schema in [Schema::Ifc4, Schema::Ifc2x3] {
            let text = export_as(&m, Origin::Internal, schema);
            assert_eq!(text.matches("IFCOPENINGELEMENT(").count(), 4);
            assert_eq!(text.matches("IFCRELVOIDSELEMENT(").count(), 4);
            assert_eq!(text.matches("IFCRELFILLSELEMENT(").count(), 2);
            assert_eq!(text.matches("IFCWINDOW(").count(), 1);
            assert_eq!(text.matches("IFCDOOR(").count(), 1);
            let opening = text.lines().find(|line| line.contains(&format!("IFCOPENINGELEMENT('{}'", own(bare)))).unwrap();
            assert!(opening.contains("'V-1'"));
            if schema == Schema::Ifc4 {
                assert!(opening.contains(".OPENING."));
                let shelf = text.lines().find(|line| line.contains(&format!("IFCOPENINGELEMENT('{}'", own(niche)))).unwrap();
                assert!(shelf.contains(".RECESS."));
            }
            assert!(text.contains(&format!("IFCWINDOW('{}'", own(pane))));
            assert!(text.contains(&format!("IFCDOOR('{}'", own(door))));
            assert!(!text.lines().any(|line| line.contains("IFCSHAPEREPRESENTATION(") && line.ends_with(",());")));
        }
    }

    #[test]
    fn curtain_parts_at_two_addresses_never_share_a_global_id() {
        use crate::curtain::Address::{Cell, HorizontalGrid, Vertical, VerticalGrid};
        let wall: u128 = 0x1234_5678_9abc_def0_0fed_cba9_8765_4321;
        let g = |a| part_global(7, wall, a, 0);
        // Packed into one number, a column ran into the row's bits: these two shared a GlobalId.
        assert_ne!(g(Cell { column: 0, row: 1 << 30 }), g(Cell { column: 1, row: 0 }));
        // And a row past 32 bits lost its top ones.
        assert_ne!(g(Cell { column: 0, row: 1 << 32 }), g(Cell { column: 0, row: 0 }));
        assert_ne!(g(Cell { column: 2, row: 3 }), g(Vertical { column: 2, row: 3 }));
        assert_ne!(g(VerticalGrid { column: 2, row: 0 }), g(HorizontalGrid { column: 2, row: 0 }));
        // The same place on the same wall keeps its GlobalId; another wall's is another.
        assert_eq!(g(Cell { column: 2, row: 3 }), g(Cell { column: 2, row: 3 }));
        assert_ne!(g(Cell { column: 2, row: 3 }), part_global(7, wall + 1, Cell { column: 2, row: 3 }, 0));
    }

    #[test]
    fn global_ids_are_22_base64_characters_and_stable() {
        let a = guid(7, 5, 12);
        assert_eq!(a.len(), 22);
        assert!(matches!(a.as_bytes()[0], b'0'..=b'3'), "{a}");
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'$'), "{a}");
        assert_eq!(a, guid(7, 5, 12));
        let all: BTreeSet<String> = (0..2000).flat_map(|id| [guid(7, 5, id), guid(7, 6, id), guid(8, 5, id)]).collect();
        assert_eq!(all.len(), 6000);
    }

    #[test]
    fn every_role_a_global_id_plays_has_a_number_of_its_own() {
        // Two roles of one number give two things written for one element (a wall's property set and a distribution
        // system keyed to the same number) one GlobalId, which a reader takes for one object.
        let mut seen: BTreeMap<u64, &str> = BTreeMap::new();
        for line in include_str!("ifc.rs").lines() {
            let line = line.strip_prefix("pub ").unwrap_or(line);
            let Some((name, value)) = line.strip_prefix("const ").and_then(|rest| rest.split_once(": u64 = ")) else { continue };
            let n: u64 = value.trim_end_matches(';').parse().unwrap_or_else(|_| panic!("{line}"));
            if let Some(other) = seen.insert(n, name) {
                panic!("{other} and {name} are both role {n}: give the newer one a number no role has");
            }
        }
        assert!(seen.len() > 40, "the roles are read from the source: {seen:?}");
    }
}
