//! Regenerate the content of a placement, leaving its frame, sheet title
//! and other placements untouched. Uses the same path for print and screen.
use super::*;
use std::sync::Arc;

fn viewport(m: &Model, id: Id) -> Option<&Viewport> {
    let Element::Viewport(v) = m.elements.get(id)? else { return None };
    Some(v)
}

pub(super) fn frozen(v: &Viewport) -> Option<View> {
    v.drawing.as_ref()?.frame(ink::frame)
}

fn inspect(stored: &StoredDrawing) -> Result<Ink, String> {
    if stored.valid() == Some(false) {
        return Err(ink::DAMAGED.into());
    }
    let result = ink::decode(stored.data());
    match &result {
        Ok(content) => stored.inspected(Some(content.view)),
        Err(why) if why == ink::DAMAGED => stored.inspected(None),
        Err(_) => {}
    }
    result
}

fn store(source: u64, content: &Ink) -> Result<Arc<StoredDrawing>, String> {
    let stored = StoredDrawing::new(source, ink::encode(content)?.into());
    stored.inspected(Some(content.view));
    Ok(Arc::new(stored))
}

/// A source edit invalidates all results for its model revision. Persisted
/// manual drawings stay on their approved revision, including in the PDF.
pub(super) fn cached(m: &Model, id: Id, v: &Viewport) -> Result<Option<Arc<Ink>>, String> {
    let cache = &m.derived.drawings;
    if let Some(content) = cache.get(m, id) {
        return Ok(Some(content));
    }
    let Some(stored) = &v.drawing else {
        return Ok(None);
    };
    if !v.manual_update && cache.source(m)? != stored.source {
        return Ok(None);
    }
    let content = match inspect(stored) {
        Ok(content) => Arc::new(content),
        Err(_) if !v.manual_update && stored.valid() == Some(false) => return Ok(None),
        Err(why) => return Err(why),
    };
    cache.remember(m, id, &content);
    Ok(Some(content))
}

pub fn drawing_status(m: &Model, id: Id) -> Result<&'static str, String> {
    let Some(v) = viewport(m, id) else {
        return Err(format!("element {id} is not a placed drawing"));
    };
    if m.elements.get(v.view).is_none() {
        return Ok("missing");
    }
    if !v.manual_update && m.derived.drawings.get(m, id).is_some() {
        return Ok("current");
    }
    let Some(saved) = &v.drawing else {
        return Ok("unloaded");
    };
    // The manual snapshot is the authoritative drawing. Check it once,
    // even when a manager query precedes the first preview of the layout.
    if v.manual_update
        && saved.valid().is_none()
        && let Err(why) = inspect(saved)
        && saved.valid().is_none()
    {
        return Err(why);
    }
    if saved.valid() == Some(false) {
        return Ok("damaged");
    }
    Ok(if saved.source == m.derived.drawings.source(m)? { "current" } else { "modified" })
}

pub(super) fn append(d: &mut Drawing, drawn: &mut Vec<(usize, Id)>, content: &Ink, vid: Id, (x, y): (f32, f32)) {
    let start = d.prims.len();
    let (dx, dy) = (x - content.origin.0, y - content.origin.1);
    for ((p, &part), &pen) in content.prims.iter().zip(&content.parts).zip(&content.pens) {
        d.own(Some(vid));
        d.part(part);
        d.push(if dx == 0. && dy == 0. { p.clone() } else { p.clone().moved(dx, dy) });
        if let Some(slot) = d.pens.last_mut() {
            *slot = pen;
        }
    }
    drawn.extend(content.trace.iter().map(|(i, k)| (i + start, *k)));
    for note in &content.notes {
        if d.notes.len() < 32 && !d.notes.contains(note) {
            d.notes.push(note.clone());
        }
    }
}

fn make(m: &Model, id: Id, work: &Work, scene: &mut Option<view3d::Scene>) -> Result<Arc<Ink>, String> {
    let v = viewport(m, id).ok_or("missing drawing")?;
    let (view, origin) = frame_in(m, work, id).ok_or("cannot frame the drawing")?;
    make_at(m, (id, v), work, scene, view, origin)
}

pub(super) fn make_at(
    m: &Model,
    (id, v): (Id, &Viewport),
    work: &Work,
    scene: &mut Option<view3d::Scene>,
    view: View,
    origin: (f32, f32),
) -> Result<Arc<Ink>, String> {
    let mut d = Drawing::new(page(m.sheet_paper(v.sheet).ok_or("missing layout")?));
    d.weights = m.line_weights().at(m.units.default_scale());
    d.own(Some(id));
    let mut trace = Vec::new();
    let titled = view_into(&mut d, m, work, scene, v.view, view, origin, &mut trace, Some((id, v))).ok_or("cannot draw source view")?;
    Ok(Arc::new(Ink { view, origin, titled, prims: d.prims, parts: d.parts, pens: d.pens, trace, notes: d.notes }))
}

/// Prepare a batch in isolation. Nothing is installed until every selected
/// placement can be made and encoded. Source geometry stays editable.
pub fn prepare_drawings(m: &Model, ids: &[(Id, bool, bool)], force: bool) -> Result<Vec<(Id, Viewport, Arc<Ink>)>, String> {
    let (work, mut scene) = (Work::new(), None);
    let mut changed = Vec::with_capacity(ids.len());
    for &(id, manual, stored) in ids {
        let mut v = viewport(m, id).ok_or("missing drawing")?.clone();
        if manual && !stored {
            return Err("a manually updated drawing must be stored in the project".into());
        }
        let current = if force { None } else { cached(m, id, &v)? };
        let content = match current {
            Some(c) => c,
            None => make(m, id, &work, &mut scene)?,
        };
        if stored {
            if force || !v.manual_update || v.drawing.is_none() {
                v.drawing = Some(store(m.derived.drawings.source(m)?, &content)?);
            }
        } else {
            v.drawing = None;
        }
        v.manual_update = manual;
        v.external_only = !stored;
        changed.push((id, v, content));
    }
    Ok(changed)
}

/// Save the most recent *displayed* automatic drawings. An unopened,
/// modified layout stays lazy. Its source stamp prevents stale ink from
/// being reused on activation. Do not recalculate layouts on save.
pub fn with_displayed_drawings(m: &Model) -> Result<Cow<'_, Model>, String> {
    let mut result = Cow::Borrowed(m);
    for (&id, e) in m.elements.iter() {
        let Element::Viewport(v) = e else { continue };
        if v.manual_update || v.external_only {
            continue;
        }
        let Some(ink) = m.derived.drawings.get(m, id) else {
            continue;
        };
        let source = m.derived.drawings.source(m)?;
        if v.drawing.as_ref().is_some_and(|d| d.source == source && d.valid() == Some(true)) {
            continue;
        }
        if let Some(Element::Viewport(copy)) = result.to_mut().elements.get_mut(id) {
            copy.drawing = Some(store(source, &ink)?);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placement(manual: bool) -> (Model, Id) {
        let mut m = Model::new("Stored views");
        let sheet = m.insert(Element::Sheet(crate::model::Sheet {
            name: "Layout".into(),
            number: "01".into(),
            size: "A3".into(),
            ..Default::default()
        }));
        let view = m.guid(m.levels()[0].0);
        let id = m.insert(Element::Viewport(Viewport {
            manual_update: manual,
            external_only: false,
            drawing: None,
            polygon: Vec::new(),
            sheet: m.guid(sheet),
            view,
            at: P2(120., 100.),
            scale: 100.,
            angle: 0.,
            follow_scale: true,
            detail_number: None,
            crop: Some([P2(-1000., -1000.), P2(3000., 3000.)]),
            anchor: 4,
            transparent: false,
            hide_title: true,
            title_layout: None,
            border: false,
        }));
        (m, id)
    }

    fn put(m: &mut Model, id: Id, data: &str) {
        let source = m.derived.drawings.source(m).unwrap();
        let Some(Element::Viewport(v)) = m.elements.get_mut(id) else { panic!() };
        v.drawing = Some(Arc::new(StoredDrawing::new(source, data.into())));
    }

    fn fresh(m: &Model, id: Id) -> Arc<Ink> {
        make(m, id, &Work::new(), &mut None).unwrap()
    }

    #[test]
    fn drawing_ink_damaged_manual_requires_an_explicit_update() {
        let (mut m, id) = placement(true);
        put(&mut m, id, "bad snapshot");
        let before = m.clone();
        assert_eq!(drawing_status(&m, id).unwrap(), "damaged");
        assert_eq!(m, before);
        assert!(cached(&m, id, viewport(&m, id).unwrap()).is_err());
        assert!(frame(&m, id).is_none());
        assert!(prepare_drawings(&m, &[(id, true, true)], false).is_err());
        assert!(matches!(with_displayed_drawings(&m).unwrap(), Cow::Borrowed(_)));
        let refreshed = prepare_drawings(&m, &[(id, true, true)], true).unwrap();
        assert!(refreshed[0].1.manual_update);
        assert!(inspect(refreshed[0].1.drawing.as_ref().unwrap()).is_ok());
    }

    #[test]
    fn drawing_ink_damaged_automatic_is_replaced_on_save_even_with_a_matching_source() {
        let (mut m, id) = placement(false);
        put(&mut m, id, "bad snapshot");
        let v = viewport(&m, id).unwrap();
        assert!(cached(&m, id, v).unwrap().is_none());
        assert_eq!(drawing_status(&m, id).unwrap(), "damaged");
        let content = fresh(&m, id);
        m.derived.drawings.remember(&m, id, &content);
        let repaired = with_displayed_drawings(&m).unwrap();
        let restored = cached(&repaired, id, viewport(&repaired, id).unwrap()).unwrap().unwrap();
        assert_eq!(restored.view, content.view);
        assert_eq!(drawing_status(&repaired, id).unwrap(), "current");
        assert_eq!(v.drawing.as_ref().unwrap().data(), "bad snapshot");
    }

    #[test]
    fn drawing_ink_frozen_sizes_follow_the_saved_frame_until_refresh() {
        let (mut m, id) = placement(true);
        let mut saved = fresh(&m, id);
        let view = View { width: 125, height: 250, scale: 0.05, cx: 500., cy: 1000., angle: 0. };
        Arc::get_mut(&mut saved).unwrap().view = view;
        put(&mut m, id, &ink::encode(&saved).unwrap());
        let v = viewport(&m, id).unwrap();
        let source = v.view;
        assert!(!follows_scale(&m, source, 50.));
        assert_eq!(frame(&m, id).unwrap().0, view);
        assert_eq!(placed_size(&m, v, v.scale), Some(P2(25., 50.)));
        assert_eq!(source_frame(&m, v), Some([P2(-750., -1500.), P2(1750., 3500.)]));
        assert_eq!(corners(&m, id).unwrap()[0], P2(107.5, 125.));
        assert!(v.drawing.as_ref().unwrap().valid().is_none(), "geometry should only need the header");
        assert_eq!(drawing_status(&m, id).unwrap(), "current");
        follow_scale(&mut m, source, 50.);
        assert_eq!(viewport(&m, id).unwrap().scale, 100.);
        let refreshed = prepare_drawings(&m, &[(id, true, true)], true).unwrap();
        assert_eq!(refreshed[0].2.view.width, 200);
        assert_eq!(refreshed[0].2.view.height, 200);
    }
}
