//! What `bcf` has beside its part in `openarchistudio-exchange`.

use crate::commands::bad;
use crate::commands::only;
use crate::commands::string;
use crate::engine::Session;
use crate::ids::Id;
use crate::model::Element;
use crate::model::MAX_TEXT;
pub use openarchistudio_exchange::bcf::*;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;

pub(crate) fn read(_: &mut Session, p: &Value) -> Result<Value, String> {
    let c = "bcf_read";
    only(c, p, &["path"])?;
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "path is required"))?;
    let (version, topics) = archive(Path::new(&path)).map_err(|e| bad(c, e))?;
    Ok(json!({"version": version, "topics": topics}))
}

pub(crate) fn open(s: &mut Session, p: &Value) -> Result<Value, String> {
    let c = "bcf_view";
    only(c, p, &["path", "topic", "viewpoint"])?;
    let path = string(c, p, "path")?.ok_or_else(|| bad(c, "path is required"))?;
    let (_, issues) = archive(Path::new(&path)).map_err(|e| bad(c, e))?;
    let topic = string(c, p, "topic")?.ok_or_else(|| bad(c, "topic GUID is required"))?;
    let issue = issues.iter().find(|i| i.guid.eq_ignore_ascii_case(&topic)).ok_or_else(|| bad(c, "BCF topic was not found"))?;
    let wanted = string(c, p, "viewpoint")?;
    let viewpoint = issue
        .viewpoints
        .iter()
        .find(|v| wanted.as_ref().map_or(v.camera.is_some(), |w| v.guid.eq_ignore_ascii_case(w)))
        .ok_or_else(|| bad(c, "BCF viewpoint was not found"))?;
    let camera = viewpoint.camera.as_ref().ok_or_else(|| bad(c, "this viewpoint has no camera"))?;
    let federation = crate::link::for_coordination(&s.model, &[]);
    let ids = index(&federation);
    let mut missing = BTreeSet::new();
    let mut resolve_ids = |components: &[Component]| -> BTreeSet<Id> {
        components
            .iter()
            .filter_map(|r| match resolve(r, &federation, &ids) {
                Some(id) => Some(id),
                None => {
                    missing.insert(if r.ifc_guid.is_empty() { r.authoring_tool_id.clone() } else { r.ifc_guid.clone() });
                    None
                }
            })
            .collect()
    };
    let selected = resolve_ids(&viewpoint.selection);
    let exceptions = resolve_ids(&viewpoint.exceptions);
    let mut view = model_view(camera).map_err(|e| bad(c, e))?;
    // Graphics overrides for a placed link need a stable placement mapping, which model graphics do not yet store.
    let hidden = s.model.elements.iter().filter_map(|(&id, e)| {
        let visible = viewpoint.default_visibility != exceptions.contains(&id);
        (!visible && !matches!(e, Element::View3D(_) | Element::Link(_))).then_some(id)
    });
    for id in hidden {
        let guid = s.model.guid(id);
        view.graphics.elements.insert(guid, crate::graphics::Override { hidden: true, ..Default::default() });
    }
    let title: String = issue.title.chars().filter(|c| !c.is_control()).take(MAX_TEXT / 8).collect();
    let title = if title.trim().is_empty() { "BCF viewpoint" } else { title.trim() };
    let name = format!("BCF - {title}");
    view.name = if s.model.view_named(&name).is_none() {
        name.clone()
    } else {
        (2..).map(|n| format!("{name} ({n})")).find(|n| s.model.view_named(n).is_none()).unwrap_or(name)
    };
    let name = view.name.clone();
    let view_id = s.model_mut().insert(Element::View3D(view));
    let warnings: Vec<_> = [
        (camera_roll(camera), "BCF camera roll is shown with the project's vertical up"),
        (
            exceptions.iter().any(|&id| crate::link::is_linked(id)) || !viewpoint.default_visibility && !federation.origins.is_empty(),
            "component visibility exceptions in linked models are not persisted in the view",
        ),
    ]
    .into_iter()
    .filter_map(|(show, message)| show.then_some(message))
    .collect();
    Ok(json!({"view":view_id, "name":name, "selected":selected, "unresolved":missing, "warnings":warnings}))
}
