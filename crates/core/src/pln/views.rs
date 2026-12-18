//! AC27 public view definitions and references from live paper drawings.
use super::*;
use crate::{
    browser::{Folder, Item, SourcePlacement, SourceView},
    geom::P2,
    model::{Element, PlanView, Viewport},
};

fn pair(v: Data<'_>, at: usize) -> Result<[P2; 2]> {
    let [x, y, a, b] = v.point(at)?;
    require(a > x && b > y, "empty frame")?;
    Ok([P2(x, y), P2(a, b)])
}

fn read(db: &Records, id: Id, folder: &str) -> Result<(SourceView, Option<i32>)> {
    let node = db.get(id);
    let source = db.one(node, "view-source")?;
    let options = db.one(source, "view-options")?;
    let mut name = node.text(63)?;
    let mut code = String::new();
    let mut level = None;
    let (kind, base) = ["story", "sheet-index", "document-3d", "interior-source", "worksheet", "axonometry"]
        .into_iter()
        .find_map(|k| db.link(source, k).ok().map(|b| (k, b)))
        .ok_or("view source")?;
    let v = db.get(base);
    let label = match kind {
        "story" => {
            let floor = i32::from(v.short(60)? as i16);
            level = Some(floor);
            code = format!("{}.", floor + 1);
            v.text(64)?
        }
        "sheet-index" => v.text(83)?,
        "document-3d" => {
            code = v.text(59)?;
            v.text(65 + 2 * v.int(59)?)?
        }
        "interior-source" => {
            code = v.text(66 + 2 * v.int(60)?)?;
            v.text(60)?
        }
        "worksheet" => {
            code = v.text(61)?;
            v.text(67 + 2 * v.int(61)?)?
        }
        _ => "Axonometry".into(),
    };
    if name.trim().is_empty() {
        name = label;
    }
    let get = |kind| db.one(options, kind).and_then(|v| v.text(53)).unwrap_or_default();
    let scale = db.one(options, "view-scale")?.int(47)? as f64;
    require((1.0..=100000.).contains(&scale), "saved scale")?;
    let zoom = db.one(options, "view-zoom").ok().filter(|v| v.byte(47) == Ok(1)).and_then(|v| pair(v, 90).ok());
    Ok((
        SourceView {
            id: native_guid(id),
            source: native_guid(base),
            name,
            folder: folder.into(),
            code,
            kind: kind.into(),
            scale,
            zoom,
            layers: get("view-layers"),
            pens: get("view-pens"),
            model_options: get("view-model"),
            overrides: get("view-overrides"),
            dimensions: get("view-dimensions"),
            renovation: get("view-renovation"),
            placements: Vec::new(),
        },
        level,
    ))
}

impl Project<'_> {
    pub(super) fn saved_views(&mut self) -> Result<()> {
        let db = self.db;
        let mut seen = HashSet::new();
        let mut folders = Vec::new();
        let mut sources = Vec::new();
        let mut labels = HashSet::new();
        for group in db.ids("view-folder").iter().copied().map(Some).chain([None]) {
            let (folder, ids) = match group {
                Some(g) => {
                    let v = db.get(g);
                    (v.text(65).unwrap_or_default(), db.many(v, "saved-view"))
                }
                None => (String::new(), db.ids("saved-view").to_vec()),
            };
            let mut rows = Vec::new();
            for id in ids {
                if !seen.insert(id) {
                    continue;
                }
                self.progress.check()?;
                let (data, level) = match read(db, id, &folder) {
                    Ok(pair) => pair,
                    Err(e) => {
                        self.report.skip("saved view", id, &e);
                        continue;
                    }
                };
                if let Some(level) = level {
                    match self.plan_view(id, &data, level) {
                        Ok(()) => {
                            rows.push(Item::View(data.id));
                            self.report.partial(id, "saved plan without complete overrides");
                        }
                        Err(e) => self.report.skip("plan view", id, &e),
                    }
                } else {
                    self.report.partial(id, "saved view settings retained without a live projection");
                }
                sources.push(data);
            }
            if !rows.is_empty() && !folder.trim().is_empty() {
                let name: String = folder.replace('/', "∕").chars().take(crate::model::MAX_TEXT).collect();
                if labels.insert(name.clone()) {
                    let mut group = Folder::new(&name);
                    group.items = rows;
                    folders.push(group);
                }
            }
        }
        let m = self.session.model_mut();
        m.browser.sources = sources;
        if !folders.is_empty() {
            m.browser.mode = crate::browser::Mode::Folders;
        }
        m.browser.views.folders.extend(folders);
        Ok(())
    }

    fn plan_view(&mut self, id: Id, data: &SourceView, floor: i32) -> Result<()> {
        let m = &self.session.model;
        let level = &self.levels.get(&floor).ok_or("missing storey")?.name;
        let level = m.view_named(level).ok_or("missing plan")?;
        let mut name = data.name.clone();
        let mut n = 1;
        while m.view_named(&name).is_some() {
            name = format!("{} · {n}", data.name);
            n += 1;
        }
        let mut plan = PlanView {
            level: m.guid(level),
            name,
            primary: false,
            ceiling: false,
            view_range: Default::default(),
            crop: None,
            crop_visible: false,
            graphics: Default::default(),
            parent: None,
            section_box: false,
            underlay: None,
            scope_box: None,
        };
        plan.graphics.scale = Some(data.scale);
        self.add_paper_element(id, Element::PlanView(plan))
    }

    pub(super) fn linked_drawing(&mut self, sheet: Id, key: Id) -> Result<bool> {
        let db = self.db;
        let id = db.link(db.get(key), "drawing")?;
        let v = db.get(id);
        let Ok(link) = db.one(v, "linked-drawing") else { return Ok(false) };
        let source = native_guid(db.one(link, "drawing-source")?.id(50)?);
        let m = self.session.model_mut();
        let Some(info) = m.browser.sources.iter_mut().find(|r| r.id == source) else { return Ok(false) };
        let frame = pair(v, 145)?;
        let [x, y] = v.point(120)?;
        let origin = P2(x, y);
        let extra = v.int(181)?.checked_mul(20).ok_or("drawing polygon length")?;
        v.bytes(185, extra)?;
        let angle = crate::model::normalize_angle(v.number(440 + extra)?.to_degrees());
        let scale = 1. / (v.number(652 + extra)? * v.number(432 + extra)?);
        require((1.0..=100000.).contains(&scale), "source scale")?;
        let sheet = native_guid(sheet);
        info.placements.push(SourcePlacement { id: native_guid(id), sheet, origin, frame, scale, angle });
        require(m.plan_view(source).is_some(), "missing live projection")?;
        require(extra == 0, "non-rectangular clipping polygon")?;
        require(angle == 0., "rotated plan frame")?;
        let at = (frame[0] + frame[1]) * 0.5;
        let crop = frame.map(|p| (p - origin) * scale);
        let vp = Viewport {
            sheet,
            view: source,
            at,
            scale,
            angle,
            follow_scale: false,
            detail_number: None,
            crop: Some(crop),
            transparent: true,
            hide_title: true,
            border: false,
            anchor: 4,
        };
        self.add_paper_element(id, Element::Viewport(vp))?;
        self.report.partial(id, "linked plan with approximate view graphics");
        Ok(true)
    }
}
