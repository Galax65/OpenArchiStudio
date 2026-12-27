//! Selection and zoom use the complete plan, including what is off screen.
//! Keep only ownership and extents after the worker finishes the drawing.
use super::{Owners, PlanCache, attached};
use crate::lang::t;
use crate::view_worker::{Cancel, Latest};
use crate::{BimApp, Sheet, Status};
use egui::Context;
use openarchistudio_core::inquiry;
use openarchistudio_core::model::{Id, Model};
use openarchistudio_core::view3d::{Caps, Scene};
use openarchistudio_core::{graphics::Look, render::Drawing};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

#[derive(Clone)]
pub(super) struct Complete {
    model: Weak<Model>,
    level: Id,
    ceiling: bool,
    scans: usize,
    owners: Owners,
}

impl Complete {
    /// A mark change proven to leave this plan untouched also preserves the
    /// IDs and bounds of the complete drawing, including off-screen elements.
    pub(super) fn advance_marks(&mut self, old: &Weak<Model>, model: &Arc<Model>, level: Id, ceiling: bool, scans: usize) {
        if self.model.ptr_eq(old) && (self.level, self.ceiling, self.scans) == (level, ceiling, scans) {
            self.model = Arc::downgrade(model);
        }
    }
}

impl PlanCache {
    fn complete_plan(&self, m: &Arc<Model>, level: Id, ceiling: bool) -> Option<&Owners> {
        let c = self.contents.as_ref()?;
        (c.level == level && c.ceiling == ceiling && c.model.ptr_eq(&Arc::downgrade(m)) && c.scans == attached(m)).then_some(&c.owners)
    }

    pub(crate) fn cached_owners(&self, m: &Arc<Model>, level: Id, ceiling: bool) -> Option<Arc<BTreeSet<Id>>> {
        self.complete_plan(m, level, ceiling).map(Owners::ids)
    }

    pub(crate) fn remember_plan(&mut self, m: &Arc<Model>, level: Id, ceiling: bool, owners: Owners) {
        self.contents = Some(Complete { model: Arc::downgrade(m), level, ceiling, scans: attached(m), owners });
    }
}

enum Action {
    Instances(Value),
    /// The ID dialog shows just the IDs found, and keeps its status message.
    Fit {
        ids: Vec<Id>,
        explicit: bool,
    },
}

struct Pending {
    sheet: Sheet,
    selection: Vec<Id>,
    model: Arc<Model>,
    level: Id,
    ceiling: bool,
    scans: usize,
    action: Action,
    sent: bool,
}

type Draw = (Arc<Model>, Id, bool);
fn draw((m, level, ceiling): Draw, cancel: &Cancel) -> Option<Owners> {
    if cancel.cancelled() {
        return None;
    }
    let owners = Owners::draw(&m, level, ceiling);
    (!cancel.cancelled()).then_some(owners)
}

#[derive(Clone)]
enum Source {
    Scene(Arc<Scene>, Option<Arc<Caps>>),
    Document(Arc<Drawing>),
}

#[derive(Clone)]
struct Spatial {
    model: Arc<Model>,
    view: Option<Id>,
    source: Source,
}

impl Spatial {
    fn new(app: &BimApp, model: Arc<Model>) -> Option<Self> {
        let view = app.layer_id();
        let source = if let Some(id) = app.vector_document() {
            Source::Document(app.paper.owners(&app.session.model, id)?)
        } else {
            let (scene, caps) = app.orbit.selection_scene(&model, view)?;
            Source::Scene(scene, caps)
        };
        Some(Self { model, view, source })
    }

    fn ids(self, cancel: &Cancel) -> Option<BTreeSet<Id>> {
        let ids = match self.source {
            Source::Document(page) => page.owners.iter().flatten().copied().collect(),
            Source::Scene(scene, caps) => {
                let look = Look::of_3d_view(&self.model, self.view);
                crate::find_select::scene_ids(&scene, caps.as_deref(), &look, cancel)
            }
        };
        let ids = ids.into_iter().filter(|&id| self.view.is_none_or(|v| self.model.layer_visible(v, id))).collect();
        (!cancel.cancelled()).then_some(ids)
    }

    // Panning and changing the zoom alone keep the same scene.
    fn current(&self, app: &mut BimApp) -> bool {
        if app.sheet != Sheet::View3D || app.layer_id() != self.view || !Arc::ptr_eq(&self.model, &app.view_model()) {
            return false;
        }
        match (&self.source, app.vector_document()) {
            (Source::Document(page), Some(id)) => app.paper.owners(&app.session.model, id).is_some_and(|p| Arc::ptr_eq(&p, page)),
            (Source::Scene(scene, caps), None) => app
                .orbit
                .selection_scene(&self.model, self.view)
                .is_some_and(|(s, c)| Arc::ptr_eq(scene, &s) && caps.as_ref().map(Arc::as_ptr) == c.as_ref().map(Arc::as_ptr)),
            _ => false,
        }
    }
}

struct Instances {
    params: Value,
    selection: Vec<Id>,
    input: Spatial,
    worker: Option<Latest<Spatial, BTreeSet<Id>>>,
}

#[derive(Default)]
pub(crate) struct PlanQueries {
    pending: Option<Pending>,
    worker: Option<Latest<Draw, Owners>>,
    instances: Option<Instances>,
}

impl PlanQueries {
    pub(crate) fn unsent(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| !p.sent) || self.instances.as_ref().is_some_and(|p| p.worker.is_none())
    }

    pub(crate) fn busy(&self) -> bool {
        self.pending.is_some() || self.instances.is_some()
    }
}

impl BimApp {
    pub(crate) fn scene_instances(&mut self, model: Arc<Model>, params: Value) {
        self.plan_queries = Default::default();
        let Some(input) = Spatial::new(self, model) else {
            self.status = Status { text: t("Wait for the view to finish drawing").into(), error: true };
            return;
        };
        if cfg!(test) {
            if let Some(ids) = input.ids(&Cancel::default()) {
                self.apply_instances(params, Some(&ids));
            }
        } else {
            self.plan_queries.instances = Some(Instances { params, selection: self.selection.clone(), input, worker: None });
        }
    }

    fn poll_instances(&mut self, ctx: &Context, mut pending: Instances) {
        if self.opening_busy()
            || self.selection != pending.selection
            || ctx.input(|i| i.key_pressed(egui::Key::Escape))
            || !pending.input.current(self)
        {
            return;
        }
        let worker = pending.worker.get_or_insert_with(|| {
            let wake = ctx.clone();
            let work = Latest::new(Spatial::ids, move || wake.request_repaint());
            work.request(pending.input.clone());
            work
        });
        if let Some(error) = worker.start().err().or_else(|| worker.take_error()) {
            self.status = Status { text: error, error: true };
        } else if let Some(ids) = worker.take() {
            self.apply_instances(pending.params, Some(&ids));
        } else {
            self.plan_queries.instances = Some(pending);
            ctx.request_repaint_after(std::time::Duration::from_millis(32));
        }
    }

    pub(crate) fn plan_instances(&mut self, model: Arc<Model>, level: Id, ceiling: bool, params: Value) {
        self.query_plan(model, level, ceiling, Action::Instances(params));
    }

    pub(crate) fn show_plan_selection(&mut self, ids: Vec<Id>, explicit: bool) {
        if let Some(level) = inquiry::selection_level(&self.session.model, &ids) {
            self.query_plan(Arc::clone(&self.session.model), level, false, Action::Fit { ids, explicit });
        } else {
            self.plan_queries = Default::default();
            self.no_plan(explicit);
        }
    }

    fn no_plan(&mut self, explicit: bool) {
        if explicit {
            self.status = Status { text: t(openarchistudio_i18n::msg!("No plan for this selection")).into(), error: true };
        }
    }

    fn query_plan(&mut self, model: Arc<Model>, level: Id, ceiling: bool, action: Action) {
        self.plan_queries.instances = None;
        if let Some(owners) = self.canvas.drawing.complete_plan(&model, level, ceiling).cloned() {
            self.finish_query(level, action, &owners);
            return;
        }
        let scans = attached(&model);
        let sent = self
            .plan_queries
            .pending
            .as_ref()
            .is_some_and(|p| p.sent && p.level == level && p.ceiling == ceiling && p.scans == scans && Arc::ptr_eq(&p.model, &model));
        let pending = Pending { sheet: self.sheet, selection: self.selection.clone(), model, level, ceiling, scans, action, sent };
        // As with canvases and sheets, a harness without an event loop
        // delivers the very same drawing to the consumer synchronously.
        if cfg!(test) {
            let owners = Owners::draw(&pending.model, level, ceiling);
            self.accept_plan(pending, owners);
        } else {
            self.plan_queries.pending = Some(pending);
        }
    }

    fn finish_query(&mut self, level: Id, action: Action, owners: &Owners) {
        self.plan_queries = Default::default();
        match action {
            Action::Instances(params) => self.apply_instances(params, Some(&owners.ids())),
            Action::Fit { ids, explicit } => {
                if let Some([lo, hi]) = owners.bounds(&ids) {
                    self.open_sheet(Sheet::Plan(level));
                    self.canvas.show(level, lo, hi);
                    if explicit {
                        self.selection = ids;
                        self.keep_visible_selection();
                    }
                } else {
                    self.no_plan(explicit);
                }
            }
        }
    }

    fn current_plan(&mut self, pending: &Pending) -> bool {
        if self.sheet != pending.sheet
            || self.opening_busy()
            || self.selection != pending.selection
            || pending.scans != attached(&pending.model)
        {
            return false;
        }
        match pending.action {
            Action::Instances(_) => Arc::ptr_eq(&pending.model, &self.view_model()),
            Action::Fit { .. } => Arc::ptr_eq(&pending.model, &self.session.model),
        }
    }

    fn accept_plan(&mut self, pending: Pending, owners: Owners) {
        self.canvas.drawing.remember_plan(&pending.model, pending.level, pending.ceiling, owners.clone());
        self.finish_query(pending.level, pending.action, &owners);
    }

    pub(crate) fn poll_plan_query(&mut self, ctx: &Context) {
        if let Some(pending) = self.plan_queries.instances.take() {
            self.poll_instances(ctx, pending);
            return;
        }
        let Some(mut pending) = self.plan_queries.pending.take() else { return };
        // No late result may change selection or zoom after the user edits,
        // hides an item temporarily, switches tabs or picks something else.
        if !self.current_plan(&pending) || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.plan_queries = Default::default();
            return;
        }
        let cache = &self.canvas.drawing;
        if let Some(owners) = cache.complete_plan(&pending.model, pending.level, pending.ceiling).cloned() {
            self.finish_query(pending.level, pending.action, &owners);
            return;
        }
        let worker = self.plan_queries.worker.get_or_insert_with(|| {
            let wake = ctx.clone();
            Latest::new(draw, move || wake.request_repaint())
        });
        if !pending.sent {
            worker.request((Arc::clone(&pending.model), pending.level, pending.ceiling));
            pending.sent = true;
        }
        if let Some(error) = worker.start().err().or_else(|| worker.take_error()) {
            self.plan_queries = Default::default();
            self.status = Status { text: error, error: true };
        } else if let Some(owners) = worker.take() {
            self.accept_plan(pending, owners);
        } else {
            self.plan_queries.pending = Some(pending);
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::engine::Session;
    use openarchistudio_core::geom::P2;
    use openarchistudio_core::render::{self, View};

    fn walls() -> (BimApp, Id, Vec<Id>) {
        let mut s = Session::new();
        s.script(
            r#"wall {"points":[[0,0],[1500,0]]}
wall {"points":[[75000,0],[77000,0]]}"#,
        )
        .unwrap();
        let level = s.model.levels()[0].0;
        let ids = s.model.elements.iter().filter(|(_, e)| e.category() == "wall").map(|(i, _)| *i).collect();
        let mut app = BimApp::new(s);
        app.open_sheet(Sheet::Plan(level));
        (app, level, ids)
    }

    #[test]
    fn plan_owners_fit_in_3d_stays_in_the_view_and_frames_only_the_selected_wall() {
        let (mut app, _, ids) = walls();
        app.open_3d(None);
        let model = Arc::clone(&app.session.model);
        let scene = Arc::new(Scene::new(&model));
        let whole = scene.fit(45., 30., 800, 600);
        app.selection = vec![ids[1]];
        app.ac_fit_selection();
        app.selection.clear();
        let ctx = egui::Context::default();
        assert!(app.orbit.prepare_fit(&ctx, &model).is_none());
        assert!(app.orbit.busy());
        app.orbit.camera = Some(whole);
        app.orbit.scene = Some((Arc::clone(&model), Arc::clone(&scene)));
        assert!(app.orbit.prepare_fit(&ctx, &model).is_none());
        assert!(!app.orbit.busy());
        assert!(app.sheet == Sheet::View3D);
        let fitted = app.orbit.camera.unwrap();
        assert!(fitted.target[0] > 74_000. && fitted.scale > whole.scale);
        assert_eq!((fitted.azimuth, fitted.elevation, fitted.lens), (whole.azimuth, whole.elevation, whole.lens));
        let cut = app.orbit.look(&model).with_section_box(Some(([-500.; 3], [5000.; 3])));
        assert_eq!(scene.fit_selected(whole, &cut, &ids[1..]), whole);
        app.orbit.fit();
        assert!(app.orbit.prepare_fit(&ctx, &model).is_none());
        assert_eq!(app.orbit.camera, Some(whole));
    }

    #[test]
    fn plan_owners_select_and_fit_offscreen_instances_without_using_the_partial_canvas() {
        let (mut app, level, ids) = walls();
        let model = Arc::clone(&app.session.model);
        let view = View { width: 300, height: 200, cx: 500., cy: 0., scale: 0.1, angle: 0. };
        app.canvas.drawing.drawing(&model, level, view, false);
        assert!(app.canvas.drawing.cached_owners(&model, level, false).is_none());
        app.selection = vec![ids[0]];
        app.select_all_instances();
        assert_eq!(app.selection, ids);
        let cached = app.canvas.drawing.cached_owners(&model, level, false).unwrap();
        let expected = render::plan(&model, level, 1600, 1000).owners.into_iter().flatten().collect::<BTreeSet<_>>();
        assert_eq!(*cached, expected);
        let fitted = app.canvas.drawing.complete_plan(&model, level, false).unwrap().bounds(&ids).unwrap();
        assert_eq!(Some((level, fitted)), inquiry::shown(&model, &ids));
        let [P2(left, _), P2(right, _)] = fitted;
        assert!(left < 1000. && right > 75000.);
        app.canvas.drawing.drawing(&model, level, View { cx: 76000., scale: 0.2, ..view }, false);
        app.ac_fit_selection();
        assert!(Arc::ptr_eq(&cached, &app.canvas.drawing.cached_owners(&model, level, false).unwrap()));
        assert!(app.canvas.drawing.cached_owners(&model, level, true).is_none());
        assert!(app.canvas.drawing.cached_owners(&model, level + 1, false).is_none());
        assert!(app.canvas.drawing.cached_owners(&Arc::new((*model).clone()), level, false).is_none());
        app.selection = vec![ids[1]];
        app.temp_hide(false);
        app.selection = vec![ids[0]];
        app.select_all_instances();
        assert_eq!(app.selection, [ids[0]]);
        let hidden = app.view_model();
        assert!(!app.canvas.drawing.cached_owners(&hidden, level, false).unwrap().contains(&ids[1]));
        assert!(app.canvas.drawing.cached_owners(&model, level, false).is_none());
    }

    #[test]
    fn plan_owners_ignore_a_late_result_after_the_selection_or_model_changes() {
        let (mut app, level, ids) = walls();
        app.selection = vec![ids[0]];
        let model = Arc::clone(&app.session.model);
        let pending = Pending {
            sheet: app.sheet,
            selection: app.selection.clone(),
            model,
            level,
            ceiling: false,
            scans: 0,
            sent: true,
            action: Action::Fit { ids: app.selection.clone(), explicit: true },
        };
        assert!(app.current_plan(&pending));
        app.selection = vec![ids[1]];
        assert!(!app.current_plan(&pending));
        app.selection = pending.selection.clone();
        app.session.execute("wall", &serde_json::json!({"points":[[0,1000],[5000,1000]]})).unwrap();
        assert!(!app.current_plan(&pending));
        app.plan_queries.pending = Some(pending);
        assert!(!app.settled());
        app.poll_plan_query(&Context::default());
        assert!(!app.plan_queries.busy());
    }
}
