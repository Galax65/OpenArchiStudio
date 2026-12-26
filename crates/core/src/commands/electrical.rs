//! Voltages, distribution systems, wires, demand factors, panels and their schedules.

use super::*;

/// A number of `unit` under `key`, finite and of any size: the setting's own check says how large it may be.
pub(super) fn amount(c: &str, p: &Value, key: &str, unit: &str) -> Result<Option<f64>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => {
            v.as_f64().filter(|x| x.is_finite()).map(Some).ok_or_else(|| bad(c, format!("`{key}` must be a number of {unit}, got {v}")))
        }
        None => Ok(None),
    }
}

/// A whole number under `key`, from 0 to 255.
pub(super) fn small(c: &str, p: &Value, key: &str) -> Result<Option<u8>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| bad(c, format!("`{key}` must be a whole number from 0 to 255, got {v}"))),
        None => Ok(None),
    }
}

/// The text under `key` to set: none when it isn't given (what it was stays), none inside when it is "" (taken away).
pub(super) fn clearable(c: &str, p: &Value, key: &str) -> Result<Option<Option<String>>, String> {
    Ok(string(c, p, key)?.map(|t| Some(t.trim().to_string()).filter(|t| !t.is_empty())))
}

pub(super) fn voltage(s: &mut Session, p: &Value) -> R {
    use crate::electrical::{MAX_VOLTAGES, Voltage};
    let c = "voltage";
    only(c, p, &["name", "nominal", "min", "max", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"voltages": s.model.voltages}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if !m.voltages.contains_key(&name) {
            return Err(bad(c, format!("there's no voltage `{name}`")));
        }
        if let Some((system, _)) = m.distribution_systems.iter().find(|(_, d)| d.voltage_names().any(|v| *v == name)) {
            return Err(bad(c, format!("voltage `{name}` is one distribution system `{system}` supplies: change or delete that first")));
        }
        m.voltages.remove(&name);
        crate::electrical::to_codes(m, "voltages", &name, None);
        return Ok(json!({"deleted": name}));
    }
    let was = m.voltages.get(&name).cloned();
    let rename = name_param(c, p, "rename")?;
    if was.is_none() && rename.is_some() {
        return Err(bad(c, format!("there's no voltage `{name}` to rename")));
    }
    let nominal = match (amount(c, p, "nominal", "volts")?, &was) {
        (Some(n), _) => n,
        (None, Some(w)) => w.nominal,
        (None, None) => return Err(bad(c, "`nominal` (volts) is required for a new voltage")),
    };
    let band = Voltage::around(nominal);
    let v = Voltage {
        nominal,
        min: amount(c, p, "min", "volts")?.or(was.as_ref().map(|w| w.min)).unwrap_or(band.min),
        max: amount(c, p, "max", "volts")?.or(was.as_ref().map(|w| w.max)).unwrap_or(band.max),
    };
    let name = match rename {
        Some(to) if to != name => {
            if m.voltages.contains_key(&to) {
                return Err(bad(c, format!("there's already a voltage `{to}`")));
            }
            m.voltages.remove(&name);
            let supplying: Vec<String> =
                m.distribution_systems.iter().filter(|(_, d)| d.voltage_names().any(|v| *v == name)).map(|(k, _)| k.clone()).collect();
            rename_entry(m, &LibKind::Voltage, &name, &to);
            crate::electrical::to_codes(m, "voltages", &name, None);
            // The systems that name it name it again in the code, as they do in the project.
            for k in supplying {
                if let Some(d) = m.distribution_systems.get(&k).cloned() {
                    crate::electrical::to_codes(m, "distribution_systems", &k, Some(json!(d)));
                }
            }
            to
        }
        _ => name,
    };
    v.check(&name).map_err(|e| bad(c, e))?;
    if !m.voltages.contains_key(&name) && m.voltages.len() >= MAX_VOLTAGES {
        return Err(bad(c, format!("the project holds up to {MAX_VOLTAGES} voltages")));
    }
    m.voltages.insert(name.clone(), v.clone());
    crate::electrical::to_codes(m, "voltages", &name, Some(json!(v)));
    Ok(json!({"name": name, "voltage": v}))
}

pub(super) fn distribution_system(s: &mut Session, p: &Value) -> R {
    use crate::electrical::{DistributionSystem, MAX_SYSTEMS};
    let c = "distribution_system";
    only(c, p, &["name", "phases", "wires", "l_l", "l_n", "l_g", "ground", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"distribution_systems": s.model.distribution_systems}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if !m.distribution_systems.contains_key(&name) {
            return Err(bad(c, format!("there's no distribution system `{name}`")));
        }
        let boards = m.panels_in(&name);
        if let Some(first) = boards.first() {
            let more = if boards.len() > 1 { format!(" and {} more", boards.len() - 1) } else { String::new() };
            return Err(bad(c, format!("distribution system `{name}` is the one board {first}{more} is on: change that first")));
        }
        m.distribution_systems.remove(&name);
        crate::electrical::to_codes(m, "distribution_systems", &name, None);
        return Ok(json!({"deleted": name}));
    }
    let was = m.distribution_systems.get(&name).cloned();
    let rename = name_param(c, p, "rename")?;
    if was.is_none() && rename.is_some() {
        return Err(bad(c, format!("there's no distribution system `{name}` to rename")));
    }
    let phases = small(c, p, "phases")?
        .or(was.as_ref().map(|w| w.phases))
        .ok_or_else(|| bad(c, "`phases` (1, 2 or 3) is required for a new distribution system"))?;
    let wires = small(c, p, "wires")?
        .or(was.as_ref().map(|w| w.wires))
        .ok_or_else(|| bad(c, "`wires` (the line conductors and the neutral) is required for a new distribution system"))?;
    let (l_l, l_n, l_g, ground) = was.map(|w| (w.l_l, w.l_n, w.l_g, w.ground)).unwrap_or_default();
    let d = DistributionSystem {
        phases,
        wires,
        l_l: clearable(c, p, "l_l")?.unwrap_or(l_l),
        l_n: clearable(c, p, "l_n")?.unwrap_or(l_n),
        l_g: clearable(c, p, "l_g")?.unwrap_or(l_g),
        ground: clearable(c, p, "ground")?.unwrap_or(ground),
    };
    let name = match rename {
        Some(to) if to != name => {
            if m.distribution_systems.contains_key(&to) {
                return Err(bad(c, format!("there's already a distribution system `{to}`")));
            }
            m.distribution_systems.remove(&name);
            rename_entry(m, &LibKind::DistributionSystem, &name, &to);
            crate::electrical::to_codes(m, "distribution_systems", &name, None);
            to
        }
        _ => name,
    };
    d.check(&name, &m.voltages).map_err(|e| bad(c, e))?;
    if !m.distribution_systems.contains_key(&name) && m.distribution_systems.len() >= MAX_SYSTEMS {
        return Err(bad(c, format!("the project holds up to {MAX_SYSTEMS} distribution systems")));
    }
    m.distribution_systems.insert(name.clone(), d.clone());
    crate::electrical::to_codes(m, "distribution_systems", &name, Some(json!(d)));
    Ok(json!({"name": name, "distribution_system": d}))
}

pub(super) fn wire_type(s: &mut Session, p: &Value) -> R {
    use crate::electrical::{MATERIALS, MAX_SIZES, MAX_WIRE_TYPES, WireSize, WireType};
    let c = "wire_type";
    only(c, p, &["name", "material", "temperature", "insulation", "note", "sizes", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"wire_types": s.model.wire_types}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.wire_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no wire type `{name}`")));
        }
        crate::electrical::to_codes(m, "wire_types", &name, None);
        return Ok(json!({"deleted": name}));
    }
    let was = m.wire_types.get(&name).cloned();
    let rename = name_param(c, p, "rename")?;
    if was.is_none() && rename.is_some() {
        return Err(bad(c, format!("there's no wire type `{name}` to rename")));
    }
    let material = string(c, p, "material")?
        .or(was.as_ref().map(|w| w.material.clone()))
        .ok_or_else(|| bad(c, format!("`material` ({}) is required for a new wire type", MATERIALS.join(", "))))?;
    let temperature = amount(c, p, "temperature", "°C")?
        .or(was.as_ref().map(|w| w.temperature))
        .ok_or_else(|| bad(c, "`temperature` (°C) is required for a new wire type"))?;
    let insulation = string(c, p, "insulation")?
        .or(was.as_ref().map(|w| w.insulation.clone()))
        .ok_or_else(|| bad(c, "`insulation` is required for a new wire type"))?;
    let note = string(c, p, "note")?.or(was.as_ref().map(|w| w.note.clone())).unwrap_or_default();
    let sizes: Vec<WireSize> = match p.get("sizes") {
        Some(v) if !absent(Some(v)) => {
            if v.as_array().is_some_and(|rows| rows.len() > MAX_SIZES) {
                return Err(bad(c, format!("`sizes` holds up to {MAX_SIZES} rows")));
            }
            serde_json::from_value(v.clone())
                .map_err(|e| bad(c, format!("`sizes` must be a list of {{section, ampacity, label?}}: {e}")))?
        }
        _ => was.map(|w| w.sizes).ok_or_else(|| bad(c, "`sizes` [{section, ampacity}, …] is required for a new wire type"))?,
    };
    let w = WireType { material, temperature, insulation, note, sizes };
    let name = match rename {
        Some(to) if to != name => {
            if m.wire_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a wire type `{to}`")));
            }
            m.wire_types.remove(&name);
            rename_entry(m, &LibKind::WireType, &name, &to);
            crate::electrical::to_codes(m, "wire_types", &name, None);
            to
        }
        _ => name,
    };
    w.check(&name).map_err(|e| bad(c, e))?;
    if !m.wire_types.contains_key(&name) && m.wire_types.len() >= MAX_WIRE_TYPES {
        return Err(bad(c, format!("the project holds up to {MAX_WIRE_TYPES} wire types")));
    }
    m.wire_types.insert(name.clone(), w.clone());
    crate::electrical::to_codes(m, "wire_types", &name, Some(json!(w)));
    Ok(json!({"name": name, "wire_type": w}))
}

/// What a command is asked to do with a value that may be unset: leave it, take it away (`""`) or set it.
pub(super) enum Change<T> {
    Keep,
    Clear,
    Set(T),
}

impl<T> Change<T> {
    pub(super) fn apply(self, to: &mut Option<T>) {
        match self {
            Change::Keep => {}
            Change::Clear => *to = None,
            Change::Set(v) => *to = Some(v),
        }
    }
}

/// `key` of `p` as a [`Change`]: not given, `""`, or what `parse` makes of it (`what`, said when it makes nothing).
pub(super) fn change<T>(c: &str, p: &Value, key: &str, what: &str, parse: impl FnOnce(&Value) -> Option<T>) -> Result<Change<T>, String> {
    match p.get(key) {
        v if absent(v) => Ok(Change::Keep),
        Some(Value::String(t)) if t.trim().is_empty() => Ok(Change::Clear),
        Some(v) => parse(v).map(Change::Set).ok_or_else(|| bad(c, format!("`{key}` must be {what}, or \"\" to take it away, got {v}"))),
        None => Ok(Change::Keep),
    }
}

/// `demand_factors`: the share of the load of the circuits of a classification that counts.
pub(super) fn demand_factors(s: &mut Session, p: &Value) -> R {
    const MAX_CLASSES: usize = 256;
    let c = "demand_factors";
    only(c, p, &["class", "factor", "delete"])?;
    let Some(class) = name_param(c, p, "class")? else {
        return Ok(json!({"demand_factors": s.model.demand_factors}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.demand_factors.remove(&class).is_none() {
            return Err(bad(c, format!("there's no demand factor for `{class}`")));
        }
        return Ok(json!({"deleted": class}));
    }
    let was = m.demand_factors.get(&class).copied();
    let factor = amount(c, p, "factor", "a share of the load")?
        .or(was)
        .ok_or_else(|| bad(c, "`factor` (above 0 up to 1) is required for a class that has none"))?;
    if !m.demand_factors.contains_key(&class) && m.demand_factors.len() >= MAX_CLASSES {
        return Err(bad(c, format!("the project holds demand factors for up to {MAX_CLASSES} classes")));
    }
    m.demand_factors.insert(class.clone(), factor);
    Ok(json!({"class": class, "factor": factor}))
}

/// What a panel schedule says, as the commands return it.
pub(super) fn panel_schedule_json(m: &Model, id: Id) -> R {
    use crate::panel_schedule as ps;
    let Some(Element::PanelSchedule(v)) = m.elements.get(id) else {
        return Err(format!("panel_schedule: element {id} is not a panel schedule"));
    };
    let l = ps::layout(m, v).map_err(|e| format!("panel_schedule: {e}"))?;
    let kind = |k: ps::Kind| match k {
        ps::Kind::Circuit => "circuit",
        ps::Kind::Continues => "continues",
        ps::Kind::Spare => "spare",
        ps::Kind::Space => "space",
    };
    let rows: Vec<Value> =
        l.rows.iter().map(|r| json!({"slot": r.slot, "kind": kind(r.kind), "circuit": r.circuit, "cells": r.cells})).collect();
    let s = &l.summary;
    Ok(json!({
        "id": id,
        "name": v.name,
        "panel": m.elements.id(v.panel),
        "template": v.template,
        "header": l.header,
        "columns": l.columns,
        "rows": rows,
        "summary": {
            "classes": s.classes.iter().map(|k| json!({"class": k.class, "installed_va": k.installed_va, "factor": k.factor, "demand_va": k.demand_va})).collect::<Vec<_>>(),
            "phases": s.phases.iter().map(|k| json!({"phase": k.phase.to_string(), "installed_va": k.installed_va, "demand_va": k.demand_va, "current_a": k.current_a})).collect::<Vec<_>>(),
            "installed_va": s.installed_va,
            "demand_va": s.demand_va,
            "current_a": s.current_a,
        },
        "notes": l.notes,
    }))
}

pub(super) const PANEL_SCHEDULE_OPTIONS: &[&str] = &["name", "template", "show_spare", "show_space", "phase_columns", "scale", "notes"];

pub(super) const PANEL_SCHEDULE_EDITS: &[&str] = &["circuit", "description", "breaker", "phase", "demand_factor", "slot", "mark", "poles"];

pub(super) fn panel_schedule(s: &mut Session, p: &Value) -> R {
    use crate::electrical;
    use crate::panel_schedule::PanelSchedule;
    let c = "panel_schedule";
    let mut keys = vec!["id", "panel"];
    keys.extend(PANEL_SCHEDULE_OPTIONS);
    keys.extend(PANEL_SCHEDULE_EDITS);
    only(c, p, &keys)?;
    let given = |k: &str| !absent(p.get(k));
    let m = &s.model;
    // The options it is asked to have.
    let optional_flag = |key: &str| -> Result<Option<bool>, String> {
        match p.get(key) {
            v if absent(v) => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(v) => Err(bad(c, format!("`{key}` must be true or false, got {v}"))),
            None => Ok(None),
        }
    };
    let (name, template, notes) = (name_param(c, p, "name")?, string(c, p, "template")?, string(c, p, "notes")?);
    let (spare, space, phases, scale) = (
        optional_flag("show_spare")?,
        optional_flag("show_space")?,
        optional_flag("phase_columns")?,
        amount(c, p, "scale", "times its size")?,
    );
    let apply = |v: &mut PanelSchedule| {
        if let Some(n) = &name {
            v.name = n.clone();
        }
        if let Some(t) = &template {
            v.template = t.trim().to_lowercase();
        }
        if let Some(b) = spare {
            v.show_spare = b;
        }
        if let Some(b) = space {
            v.show_space = b;
        }
        if let Some(b) = phases {
            v.phase_columns = b;
        }
        if let Some(x) = scale {
            v.scale = x;
        }
        if let Some(n) = &notes {
            v.notes = n.clone();
        }
    };
    let Some(idv) = p.get("id").filter(|v| !v.is_null()) else {
        // Made.
        if PANEL_SCHEDULE_EDITS.iter().any(|k| given(k)) {
            return Err(bad(
                c,
                "`circuit`, `slot` and the keys that change a circuit need the `id` of the panel schedule they are edited in",
            ));
        }
        let board = match p.get("panel") {
            v if absent(v) => return Err(bad(c, "`panel` (a distribution board) is required, or the `id` of a panel schedule")),
            Some(v) => element_id(c, m, v)?,
            None => return Err(bad(c, "`panel` is required")),
        };
        electrical::board(m, board).ok_or_else(|| bad(c, format!("element {board} is not a distribution board")))?;
        let mut v = PanelSchedule::new(String::new(), m.guid(board));
        apply(&mut v);
        if name.is_none() {
            v.name = m.free_view_name(&format!("Panel Schedule {board}"), false);
        }
        let id = s.model_mut().insert(Element::PanelSchedule(v));
        return panel_schedule_json(&s.model, id);
    };
    let id = element_id(c, m, idv)?;
    let Some(Element::PanelSchedule(old)) = m.elements.get(id) else { return Err(bad(c, format!("element {id} is not a panel schedule"))) };
    let board = m.elements.id(old.panel).ok_or_else(|| bad(c, "its board is gone"))?;
    let editing = PANEL_SCHEDULE_EDITS.iter().any(|k| given(k));
    let options = PANEL_SCHEDULE_OPTIONS.iter().any(|k| given(k)) || given("panel");
    if editing && options {
        return Err(bad(c, "change the schedule's options, or edit a circuit in it, in separate calls"));
    }
    if options {
        let mut v = old.clone();
        if let Some(b) = p.get("panel").filter(|v| !v.is_null()) {
            let nb = element_id(c, m, b)?;
            electrical::board(m, nb).ok_or_else(|| bad(c, format!("element {nb} is not a distribution board")))?;
            v.panel = m.guid(nb);
        }
        apply(&mut v);
        s.model_mut().elements.insert(id, Element::PanelSchedule(v));
        return panel_schedule_json(&s.model, id);
    }
    if !editing {
        return panel_schedule_json(m, id);
    }
    // A slot made a spare or a space.
    if given("mark") {
        let slot = match p.get("slot") {
            Some(v) => v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n >= 1),
            None => None,
        }
        .ok_or_else(|| bad(c, "`slot` (a whole number from 1) is required to mark"))?;
        let by_slot = electrical::occupied(m, board);
        let held = by_slot.get(&slot).copied();
        let holds_devices = |cid: Id| matches!(m.elements.get(cid), Some(Element::Circuit(x)) if !x.devices.is_empty());
        match (p.get("mark").and_then(Value::as_str), held) {
            (Some("spare"), None) => {
                let mut q = json!({"panel": board, "devices": [], "number": slot});
                if let Some(n) = small(c, p, "poles")? {
                    q["poles"] = json!(n);
                }
                circuit_of_model(s, &q)?;
            }
            (Some("spare"), Some(cid)) if !holds_devices(cid) => {}
            (Some("space"), None) => {}
            (Some("space"), Some(cid)) if !holds_devices(cid) => {
                s.model_mut().elements.remove(cid);
            }
            (Some("spare" | "space"), Some(cid)) => {
                return Err(bad(
                    c,
                    format!(
                        "slot {slot} is circuit {cid}'s, which holds devices: take them out first (`circuit` `remove`), or move the circuit"
                    ),
                ));
            }
            _ => return Err(bad(c, "`mark` is `spare` or `space`")),
        }
        return panel_schedule_json(&s.model, id);
    }
    // A circuit edited in the view.
    if given("poles") {
        return Err(bad(c, "`poles` only goes with `mark: spare`; change a circuit's poles with `circuit`"));
    }
    let target = match p.get("circuit") {
        v if absent(v) => return Err(bad(c, "`circuit` (the circuit to edit) is required")),
        Some(v) => element_id(c, m, v)?,
        None => return Err(bad(c, "`circuit` is required")),
    };
    let Some(Element::Circuit(x)) = m.elements.get(target) else { return Err(bad(c, format!("element {target} is not a circuit"))) };
    if x.panel != old.panel {
        return Err(bad(c, format!("circuit {target} is not on board {board}")));
    }
    let mut q = json!({"id": target});
    for (from, to) in [("description", "name"), ("breaker", "rating"), ("demand_factor", "demand_factor")] {
        if let Some(v) = p.get(from).filter(|v| !v.is_null()) {
            q[to] = v.clone();
        }
    }
    if given("slot") && given("phase") {
        return Err(bad(c, "give a `slot` or a `phase`, not both: a phase picks the slot"));
    }
    if let Some(v) = p.get("slot").filter(|v| !v.is_null()) {
        q["number"] = v.clone();
    }
    if let Some(v) = p.get("phase").filter(|v| !v.is_null()) {
        let phases =
            electrical::board_phases(m, board).ok_or_else(|| bad(c, format!("board {board} has no distribution system, so no phases")))?;
        let letter = v.as_str().map(|t| t.trim().to_uppercase());
        let want = (0..phases).find(|k| letter.as_deref() == Some(electrical::phase_letter(*k).to_string().as_str())).ok_or_else(|| {
            bad(
                c,
                format!(
                    "`phase` is one of {}, not {v}",
                    (0..phases).map(|k| electrical::phase_letter(k).to_string()).collect::<Vec<_>>().join(", ")
                ),
            )
        })?;
        if electrical::slot_phase(x.number, phases) != want {
            let n = electrical::free_number(m, board, x.poles, Some(want), Some(target)).ok_or_else(|| {
                bad(
                    c,
                    format!(
                        "board {board} has no free slots for a circuit of {} pole(s) that start on phase {}",
                        x.poles,
                        electrical::phase_letter(want)
                    ),
                )
            })?;
            q["number"] = json!(n);
        }
    }
    circuit_of_model(s, &q)?;
    panel_schedule_json(&s.model, id)
}

pub(super) fn panel(s: &mut Session, p: &Value) -> R {
    use crate::electrical;
    let c = "panel";
    only(c, p, &["id", "distribution", "mains", "slots", "supply_from"])?;
    let m = &s.model;
    let Some(given) = p.get("id").filter(|v| !absent(Some(v))) else {
        if p.as_object().is_some_and(|o| !o.is_empty()) {
            return Err(bad(c, "`id` is required: the board to change (give none to list the boards)"));
        }
        let boards: Vec<Value> =
            m.elements.iter().filter_map(|(id, _)| electrical::board(m, *id)).map(|(id, _)| board_json(m, id)).collect();
        return Ok(json!({"panels": boards}));
    };
    let id = serde_json::from_value::<Guid>(given.clone())
        .ok()
        .and_then(|g| m.elements.id(g))
        .ok_or_else(|| bad(c, format!("no element {given}")))?;
    let Some((_, board)) = electrical::board(m, id) else {
        let what = match m.elements.get(id) {
            Some(Element::Component(comp)) => comp.object.clone(),
            Some(e) => e.category().to_string(),
            None => String::new(),
        };
        return Err(bad(c, format!("element {id} is a {what}, not electrical equipment: `panel` is for distribution boards")));
    };
    let mut data = board.panel.clone().unwrap_or_default();
    change(c, p, "distribution", "the name of a distribution system", |v| v.as_str().map(|t| t.trim().to_string()))?
        .apply(&mut data.distribution);
    change(c, p, "mains", "amperes", |v| v.as_f64().filter(|x| x.is_finite()))?.apply(&mut data.mains);
    change(c, p, "slots", "a whole number of breakers", |v| v.as_u64().and_then(|n| u32::try_from(n).ok()))?.apply(&mut data.slots);
    change(c, p, "supply_from", "the id or GUID of a board", |v| {
        serde_json::from_value::<Guid>(v.clone()).ok().and_then(|g| m.elements.id(g)).map(|i| m.guid(i))
    })?
    .apply(&mut data.supply_from);
    if let Some(Element::Component(comp)) = s.model_mut().elements.get_mut(id) {
        comp.panel = Some(data.clone()).filter(|d| !d.is_empty());
    }
    Ok(board_json(&s.model, id))
}

/// A distribution board as `panel` says it: its data, the board that supplies it by id, and the boards it feeds.
pub(super) fn board_json(m: &Model, id: Id) -> Value {
    let Some((_, comp)) = crate::electrical::board(m, id) else { return Value::Null };
    let data = comp.panel.clone().unwrap_or_default();
    let totals = crate::electrical::board_totals(m, id);
    json!({
        "id": id, "object": comp.object, "variant": comp.type_name,
        "distribution": data.distribution, "mains": data.mains, "slots": data.slots,
        "supply_from": data.supply_from.and_then(|g| m.elements.id(g)), "feeds": m.panel_feeds(id),
        "circuits": crate::electrical::circuits_of(m, id),
        "installed_va": totals.as_ref().map(|t| t.installed_va), "demand_va": totals.as_ref().map(|t| t.demand_va),
        "current_a": totals.as_ref().and_then(|t| t.current_a),
    })
}
