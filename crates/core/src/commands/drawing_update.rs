//! Preparing placed drawings may build an entire plan. Commit the completed
//! revision through the normal editor transaction only if its source is current.
use super::*;
use crate::engine::PreparedDrawings;
use std::collections::BTreeSet;

const CMD: &str = "drawing_update";

fn ids(m: &Model, p: &Value, required: bool) -> Result<Vec<Id>, String> {
    if p.get("ids").is_none() && !required {
        return Ok(m.elements.iter().filter_map(|(&k, e)| matches!(e, Element::Viewport(_) | Element::Image(_)).then_some(k)).collect());
    }
    let ids = ids_param_with_limit(CMD, m, &json!({"ids":p["ids"]}), 65_536)?;
    if ids.is_empty() {
        return Err(bad(CMD, "select at least one drawing"));
    }
    Ok(ids)
}

fn image_status(s: &Session, im: &crate::model::PlacedImage) -> &'static str {
    if im.missing(&s.model) {
        return "missing";
    }
    if im.path.is_none() {
        return "current";
    }
    if s.no_files || s.central_root.is_some() {
        return "unknown";
    }
    let full = match s.model.image_path_status(im, s.path.as_deref()) {
        Ok(Some(path)) => path,
        Ok(None) => return "missing",
        Err(_) if !im.external_only => return "embedded",
        Err(_) => return "unknown",
    };
    if !full.is_file() {
        return "missing";
    }
    let Some(path) = full.to_str() else { return "unknown" };
    let Ok((pic, doc)) = imports::read_picture(CMD, s, path, im.page, None) else {
        return "missing";
    };
    let id = doc.as_ref().map_or_else(|| pic.id(), crate::pdf_in::PdfDoc::picture_id);
    if id == im.picture { "current" } else { "modified" }
}

fn list(s: &Session, p: &Value) -> R {
    only(CMD, p, &["action", "ids"])?;
    let m = &s.model;
    let mut drawings = Vec::new();
    let mut status = std::collections::BTreeMap::new();
    for id in ids(m, p, false)? {
        let mode = |manual| if manual { "manual" } else { "auto" };
        let row = match m.elements.get(id) {
            Some(Element::Viewport(v)) => json!({
                "id":id,"kind":"viewport","sheet":m.elements.id(v.sheet),"view":m.elements.id(v.view),
                "name":m.view_name(v.view).unwrap_or_default(),"mode":mode(v.manual_update),
                "stored":!v.external_only,"path":"","status":crate::sheet::drawing_status(m,id)?
            }),
            Some(Element::Image(im)) => {
                let path = im.path.as_deref().unwrap_or_default();
                let name = std::path::Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(&im.picture);
                let state = status.entry((path, im.page, &im.picture)).or_insert_with(|| image_status(s, im));
                let sheet = m.sheet(im.level).and_then(|_| m.elements.id(im.level));
                json!({"id":id,"kind":"image","sheet":sheet.unwrap_or_default(),"view":im.view.or_else(||sheet.is_none().then_some(im.level)).and_then(|g|m.elements.id(g)).unwrap_or_default(),
                "name":name,"mode":mode(im.manual_update),"stored":!im.external_only,"path":path,"status":*state})
            }
            _ => return Err(bad(CMD, format!("element {id} is not a drawing"))),
        };
        drawings.push(row);
    }
    Ok(json!({"count":drawings.len(),"drawings":drawings}))
}

fn prepare(s: &Session, p: &Value) -> Result<PreparedDrawings, String> {
    let action = string(CMD, p, "action")?.unwrap_or_default();
    match action.as_str() {
        "store" => only(CMD, p, &["action", "ids", "stored"])?,
        "update" => only(CMD, p, &["action", "ids", "path", "view"])?,
        "auto" | "manual" | "unlink" => only(CMD, p, &["action", "ids"])?,
        _ => return Err(bad(CMD, "choose list, update, auto, manual, store or unlink")),
    };
    let store = if action == "store" { Some(p["stored"].as_bool().ok_or_else(|| bad(CMD, "stored must be true or false"))?) } else { None };
    let override_path = string(CMD, p, "path")?;
    let view = id_opt(CMD, p, "view")?;
    let ids = ids(&s.model, p, true)?;
    if (view.is_some() || override_path.is_some()) && (ids.len() != 1 || (view.is_some() && override_path.is_some())) {
        return Err(bad(CMD, "relink one drawing to one source at a time"));
    }
    let mut m = Arc::clone(&s.model);
    let mut placements = Vec::new();
    let mut changes = BTreeSet::new();
    for &id in &ids {
        match s.model.elements.get(id) {
            Some(Element::Viewport(v)) => {
                if override_path.is_some() || action == "unlink" {
                    return Err(bad(CMD, "a placed view requires an internal source"));
                }
                if view.is_some() || ((action == "update" || action == "auto") && v.manual_update && v.follow_scale) {
                    refresh_frame(&mut m, id, view)?;
                }
                let manual = match action.as_str() {
                    "manual" => true,
                    "auto" => false,
                    _ => v.manual_update,
                };
                let stored = store.unwrap_or(manual || !v.external_only);
                placements.push((id, manual, stored));
            }
            Some(Element::Image(im)) => {
                if view.is_some() {
                    return Err(bad(CMD, "a picture needs a file source"));
                }
                let model = Arc::make_mut(&mut m);
                match action.as_str() {
                    "update" => {
                        if s.no_files || s.central_root.is_some() {
                            return Err(bad(CMD, "file access is unavailable in this session"));
                        }
                        let path = match &override_path {
                            Some(path) => path.clone(),
                            None => {
                                s.model.image_path(im, s.path.as_deref())?;
                                im.path.clone().ok_or_else(|| bad(CMD, "choose a source file"))?
                            }
                        };
                        let page = std::path::Path::new(&path)
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                            .then_some(im.page.unwrap_or(1));
                        let (pic, pdf) = imports::read_picture(CMD, s, &path, page, None)?;
                        model.replace_image(id, path, page, pic, pdf)?;
                        if let Some(path) = &override_path {
                            model.allow_image_file(path, page);
                        }
                    }
                    "unlink" => {
                        model.set_image_update(id, Some(false), None)?;
                        if let Some(Element::Image(i)) = model.elements.get_mut(id) {
                            i.path = None;
                        }
                    }
                    "manual" => model.set_image_update(id, Some(false), Some(true))?,
                    "auto" => model.set_image_update(id, None, Some(false))?,
                    _ => model.set_image_update(id, store.map(|v| !v), None)?,
                }
            }
            _ => return Err(bad(CMD, format!("element {id} is not a drawing"))),
        }
        changes.insert(id);
    }
    finish(s, p, m, changes, placements, action == "update" || action == "auto")
}

fn refresh_frame(m: &mut Arc<Model>, id: Id, view: Option<crate::ids::Guid>) -> Result<(), String> {
    let Some(Element::Viewport(v)) = m.elements.get(id) else {
        return Err(bad(CMD, "missing drawing"));
    };
    let mut target = v.clone();
    if let Some(view) = view {
        if m.view_name(view).is_none() {
            return Err(bad(CMD, "select a source view"));
        }
        target.view = m.guid(view);
        target.crop = None;
        target.polygon.clear();
        target.detail_number = None;
    }
    if target.follow_scale {
        target.scale = graphics::scale_of(m, target.view);
    }
    // Keep the paper anchor when a frozen source has changed size.
    target.manual_update = false;
    target.drawing = None;
    if v.anchor != 4
        && let (Some(a), Some(b)) = (sheet::placed_size(m, v, v.scale), sheet::placed_size(m, &target, target.scale))
    {
        target.at = v.at + sheet::anchor_offset(v.anchor, v.angle, a - b);
    }
    if let Some(Element::Viewport(placement)) = Arc::make_mut(m).elements.get_mut(id) {
        *placement = target;
    }

    Ok(())
}

/// A local settings dialog can change source views and placement properties
/// together. Work on its private revision so that Cancel, a failed drawing,
/// or a late result cannot leave a half-applied layout. Never dispatch
/// nested commands from a CLI, guest or replayed drawing_update request.
fn dialog(s: &Session, p: &Value) -> Result<PreparedDrawings, String> {
    only(CMD, p, &["action", "settings", "changes"])?;
    let rows = p["settings"].as_array().filter(|rows| !rows.is_empty()).ok_or_else(|| bad(CMD, "missing drawing settings"))?;
    let mut scene = Session::new();
    scene.model = s.model.clone();
    scene.no_files = true;
    let mut changes = BTreeSet::new();
    let mut placements = Vec::new();
    for row in rows {
        only(CMD, row, &["id", "mode", "stored"])?;
        let id = row["id"].as_u64().ok_or_else(|| bad(CMD, "missing drawing id"))?;
        if !changes.insert(id) {
            return Err(bad(CMD, "duplicate drawing settings"));
        }
        let manual = match row["mode"].as_str() {
            Some("manual") => true,
            Some("auto") => false,
            _ => return Err(bad(CMD, "unknown update mode")),
        };
        let stored = row["stored"].as_bool().ok_or_else(|| bad(CMD, "missing drawing storage setting"))?;
        if manual && !stored {
            return Err(bad(CMD, "manual updates require a copy in the project"));
        }
        match scene.model.elements.get(id) {
            Some(Element::Image(_)) => scene.model_mut().set_image_update(id, Some(!stored), Some(manual))?,
            Some(Element::Viewport(v)) => {
                if v.manual_update && !manual {
                    refresh_frame(&mut scene.model, id, None)?;
                }
                placements.push((id, manual, stored));
            }
            _ => return Err(bad(CMD, format!("element {id} is not a drawing"))),
        }
    }
    let commands = p["changes"].as_array().ok_or_else(|| bad(CMD, "missing layout edits"))?;
    for pair in commands {
        let Some([name, params]) = pair.as_array().map(Vec::as_slice) else { return Err(bad(CMD, "invalid layout edit")) };
        let Some(
            cmd @ ("modify"
            | "layers"
            | "document_3d"
            | "graphics"
            | "graphic_display_options"
            | "visual_style"
            | "rename"
            | "scale"
            | "detail"
            | "renovation_filters"
            | "graphic_overrides"
            | "model_options"
            | "pen_sets"
            | "master_layout"
            | "browser_move"
            | "title_block"
            | "layout_settings"),
        ) = name.as_str()
        else {
            return Err(bad(CMD, "unsupported layout edit"));
        };
        scene.execute(cmd, params)?;
    }
    finish(s, p, scene.model, changes, placements, false)
}

fn finish(
    s: &Session,
    p: &Value,
    mut m: Arc<Model>,
    changes: BTreeSet<Id>,
    placements: Vec<(Id, bool, bool)>,
    force: bool,
) -> Result<PreparedDrawings, String> {
    let prepared = crate::sheet::prepare_drawings(&m, &placements, force)?;
    for (id, new, _) in &prepared {
        if !matches!(m.elements.get(*id),Some(Element::Viewport(v)) if v==new)
            && let Some(Element::Viewport(v)) = Arc::make_mut(&mut m).elements.get_mut(*id)
        {
            *v = new.clone();
        }
    }
    Ok(PreparedDrawings {
        source: Arc::clone(&s.model),
        path: s.path.clone(),
        params: p.clone(),
        result: m,
        ink: prepared.into_iter().map(|(id, _, ink)| (id, ink)).collect(),
        ids: changes.into_iter().collect(),
    })
}
impl Session {
    pub fn can_prepare_drawings(&self) -> bool {
        !self.no_files && self.central_root.is_none()
    }

    pub fn list_drawings(model: Arc<Model>, p: &Value, path: Option<std::path::PathBuf>) -> R {
        let mut s = Self::new();
        s.model = model;
        s.path = path;
        list(&s, p)
    }
    pub fn prepare_drawings(model: Arc<Model>, p: &Value, path: Option<std::path::PathBuf>) -> Result<PreparedDrawings, String> {
        let mut s = Self::new();
        s.model = model;
        s.path = path;
        if p["action"] == "settings" { dialog(&s, p) } else { prepare(&s, p) }
    }
    pub fn give_drawings(&mut self, entry: PreparedDrawings) {
        self.prepared_drawings = Some(entry);
    }
}

pub(super) fn drawing_update(s: &mut Session, p: &Value) -> R {
    let ready = s.prepared_drawings.take();
    if p["action"] == "list" {
        return list(s, p);
    }
    let prepared = match ready {
        Some(ready)
            if s.can_prepare_drawings()
                && (p["action"] != "settings" || s.editing_group().is_none())
                && ready.params == *p
                && ready.path == s.path
                && Arc::ptr_eq(&s.model, &ready.source) =>
        {
            ready
        }
        Some(_) => return Err(bad(CMD, "source changed before drawing update")),
        None => prepare(s, p)?,
    };
    let scope = s.group_scope();
    for &id in &prepared.ids {
        if crate::link::is_linked(id) || s.model.is_pinned(id) || scope.as_ref().is_some_and(|group| !group.editable(id)) {
            return Err(bad(CMD, format!("drawing {id} cannot be edited")));
        }
    }
    s.model = prepared.result;
    for (id, ink) in prepared.ink {
        s.model.derived.drawings.remember(&s.model, id, &ink);
    }
    Ok(json!({"count":prepared.ids.len(),"ids":prepared.ids}))
}
