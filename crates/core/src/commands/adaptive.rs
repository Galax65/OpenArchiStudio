//! Adaptive objects: evaluated, captured, placed and moved.

use super::*;

pub(super) fn adaptive_evaluate(s: &mut Session, p: &Value) -> R {
    let id = element_id("adaptive_evaluate", &s.model, p.get("id").ok_or("adaptive_evaluate: id required")?)?;
    let Some(Element::Component(c)) = s.model.elements.get(id) else { return Err("adaptive_evaluate: id must name a component".into()) };
    let report = s.model.component_adaptive_evaluation(c)?;
    Ok(
        json!({"object":s.model.objects[&c.object],"definition":s.model.objects[&c.object].adaptive,"placement":report.placement,"values":c.params,"variant":c.type_name,"evaluation":report}),
    )
}

pub(super) fn adaptive_capture(s: &mut Session, p: &Value) -> R {
    let sources = p.get("sources").and_then(Value::as_array).ok_or("adaptive_capture: sources array required")?;
    if sources.is_empty() || sources.len() > 1024 {
        return Err("adaptive_capture: expected 1 to 1024 ordered sources".into());
    }
    let mut placement =
        crate::adaptive::Placement { context: "Captured project host frames (world coordinates)".into(), ..Default::default() };
    for (index, source) in sources.iter().enumerate() {
        let id = element_id("adaptive_capture", &s.model, source.get("id").ok_or("adaptive_capture: source id required")?)?;
        let Some(Element::Component(c)) = s.model.elements.get(id) else {
            return Err(format!("adaptive_capture: {id} is not a component"));
        };
        let host: crate::adaptive::Host =
            serde_json::from_value(source.get("host").cloned().ok_or("adaptive_capture: explicit host required")?)
                .map_err(|e| e.to_string())?;
        let local = s.model.component_adaptive_evaluation(c)?.host_frame(&host)?;
        let frame = local.from_local(s.model.component_axes(c)?, c.mirrored)?;
        let number = index as u32 + 1;
        placement.frames.insert(number, frame);
        placement.bindings.insert(number, crate::adaptive::ContextHost { component: s.model.guid(id), host });
    }
    Ok(json!(placement))
}

pub(super) fn adaptive_move(s: &mut Session, p: &Value) -> R {
    let c = "adaptive_move";
    let id = element_id(c, &s.model, p.get("id").ok_or("adaptive_move: id required")?)?;
    let number = p
        .get("number")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or("adaptive_move: number, an adaptive point's (1, 2, …), required")?;
    let to: [f64; 3] = serde_json::from_value(p.get("to").cloned().unwrap_or(Value::Null)).map_err(|_| bad(c, "`to` is [x, y, z]"))?;
    let Some(Element::Component(comp)) = s.model.elements.get(id) else { return Err(bad(c, format!("{id} is not a component"))) };
    let placement = s.model.adaptive_placement(comp).ok_or_else(|| bad(c, format!("{id} is not of an adaptive object")))?;
    let (axes, mirrored) = (s.model.component_axes(comp)?, comp.mirrored);
    let local = placement.frames.get(&number).ok_or_else(|| bad(c, format!("{id} has no adaptive point {number}")))?;
    let world = crate::adaptive::Frame { origin: to, ..local.from_local(axes, mirrored)? };
    let mut next = placement;
    next.frames.insert(number, world.into_local(axes, mirrored).map_err(|e| bad(c, e))?);
    if let Some(Element::Component(comp)) = s.model_mut().elements.get_mut(id) {
        comp.adaptive = Some(next);
    }
    Ok(json!({"id": id}))
}

pub(super) fn adaptive_place(s: &mut Session, p: &Value) -> R {
    only("adaptive_place", p, &["object", "variant", "placements"])?;
    let placements = p.get("placements").and_then(Value::as_array).ok_or("adaptive_place: placements array required")?;
    if placements.is_empty() || placements.len() > 1000 {
        return Err("adaptive_place: expected 1 to 1000 placements".into());
    }
    let object = placement_key("adaptive_place", &s.model, p)?.ok_or("adaptive_place: object required")?;
    if s.model.objects.get(&object).and_then(|f| f.adaptive.as_ref()).is_none() {
        return Err("adaptive_place: object must be adaptive".into());
    }
    let mut ids = Vec::new();
    for placement in placements {
        let mut args = placement.clone();
        if !args.is_object() {
            return Err("adaptive_place: each placement is an object".into());
        }
        args["object"] = json!(object);
        if let Some(t) = p.get("variant") {
            args["variant"] = t.clone();
        }
        let world: crate::adaptive::Placement = match args.get("adaptive") {
            Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(|e| format!("adaptive_place: adaptive: {e}"))?,
            _ => return Err("adaptive_place: each instance needs explicit adaptive frames".into()),
        };
        let Some(first) = world.frames.values().next() else { return Err("adaptive_place: adaptive frames are empty".into()) };
        if args.get("at").is_none_or(Value::is_null) {
            args["at"] = json!([first.origin[0], first.origin[1]]);
        }
        let id = work_plane::component(s, &args)?["id"].clone();
        let Some(Element::Component(c)) = id.as_u64().and_then(|n| s.model.elements.get(n)) else {
            return Err("adaptive_place: the instance was not made".into());
        };
        // The frames are the project's, as `adaptive_capture` gives them: the instance holds them in its own axes.
        let local = world.into_local(s.model.component_axes(c)?, c.mirrored).map_err(|e| format!("adaptive_place: {e}"))?;
        if let Some(Element::Component(c)) = id.as_u64().and_then(|n| s.model_mut().elements.get_mut(n)) {
            c.adaptive = Some(local);
        }
        ids.push(id);
    }
    Ok(json!({"ids":ids}))
}
