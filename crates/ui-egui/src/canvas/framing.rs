//! Exact plan extents can require evaluating every component on a level.
//! Keep the exact extents per canvas. The usable pixels can change while the
//! worker measures them, for example when the view controls wrap to another row.
use super::{Arc, Id, Model, View, Weak, attached, render};
use crate::view_worker::{Cancel, Latest};

#[derive(Clone)]
struct Key {
    model: Weak<Model>,
    level: Id,
    ceiling: bool,
    scans: usize,
}

impl Key {
    fn new(model: &Arc<Model>, level: Id, ceiling: bool) -> Self {
        Self { model: Arc::downgrade(model), level, ceiling, scans: attached(model) }
    }

    fn same(&self, other: &Self) -> bool {
        self.model.ptr_eq(&other.model) && self.level == other.level && self.ceiling == other.ceiling && self.scans == other.scans
    }
}

fn fit((model, key): (Arc<Model>, Key), cancel: &Cancel) -> Option<Arc<render::PlanFraming>> {
    if cancel.cancelled() {
        return None;
    }
    let bounds = render::PlanFraming::measure(&model, key.level, key.ceiling);
    (!cancel.cancelled()).then(|| Arc::new(bounds))
}

type FitWorker = Latest<(Arc<Model>, Key), Arc<render::PlanFraming>>;

#[derive(Default)]
pub(super) struct Fits {
    cached: Option<(Key, Arc<render::PlanFraming>, View)>,
    requested: Option<Key>,
    worker: Option<FitWorker>,
    control_passes: u8,
}

impl Clone for Fits {
    fn clone(&self) -> Self {
        Self { cached: self.cached.clone(), ..Self::default() }
    }
}

impl Fits {
    pub(super) fn fitted(&self, model: &Arc<Model>, level: Id, ceiling: bool, view: View) -> bool {
        self.cached.as_ref().is_some_and(|(key, _, fit)| {
            key.same(&Key::new(model, level, ceiling)) && (fit.cx, fit.cy, fit.scale) == (view.cx, view.cy, view.scale)
        })
    }

    // A user editing without moving the camera still benefits from one whole
    // drawing. This is only a choice of drawing algorithm. A new model must
    // always supply new geometry, owners and bounds.
    pub(super) fn whole_at(&self, level: Id, ceiling: bool, view: View) -> bool {
        self.cached.as_ref().is_some_and(|(key, _, fit)| {
            (key.level, key.ceiling) == (level, ceiling) && (fit.cx, fit.cy, fit.scale) == (view.cx, view.cy, view.scale)
        })
    }

    pub(super) fn pending(&self) -> bool {
        self.requested.is_some() || self.laying_out()
    }

    pub(super) fn stop(&mut self) {
        self.control_passes = 0;
        self.requested = None;
        self.worker = None;
    }

    /// Compact lays the bar out before the plan. The next pass has a camera
    /// to show Zoom and Angle for, and the pass after that gets the new height.
    pub(super) fn show_controls(&mut self) {
        self.control_passes = 2;
    }

    pub(super) fn laying_out(&self) -> bool {
        self.control_passes != 0
    }

    fn resize(&mut self, key: &Key, size: [u32; 2]) -> Option<View> {
        let (_, bounds, view) = self.cached.as_mut().filter(|(k, _, _)| k.same(key))?;
        if [view.width, view.height] != size {
            *view = bounds.fit(size[0], size[1]);
        }
        Some(*view)
    }

    pub(super) fn after_controls(
        &mut self,
        model: &Arc<Model>,
        level: Id,
        ceiling: bool,
        current: Option<View>,
        size: [u32; 2],
    ) -> Option<View> {
        // A wheel gesture, a new model or another view always wins. Only adapt
        // our own initial camera, never an ordinary resize after navigation.
        let remaining = std::mem::take(&mut self.control_passes);
        if remaining == 0 || !self.fitted(model, level, ceiling, current?) {
            return None;
        }
        self.control_passes = remaining - 1;
        if self.laying_out() {
            return None;
        }
        self.resize(&Key::new(model, level, ceiling), size)
    }

    pub(super) fn request(
        &mut self,
        ctx: &egui::Context,
        model: &Arc<Model>,
        level: Id,
        ceiling: bool,
        size: [u32; 2],
    ) -> Result<Option<View>, String> {
        let key = Key::new(model, level, ceiling);
        if let Some(view) = self.resize(&key, size) {
            self.stop();
            return Ok(Some(view));
        }
        let worker = self.worker.get_or_insert_with(|| {
            let wake = ctx.clone();
            Latest::new(fit, move || wake.request_repaint())
        });
        // Supersede the old generation before taking its result, even if it is ready.
        if !self.requested.as_ref().is_some_and(|k| k.same(&key)) {
            worker.request((Arc::clone(model), key.clone()));
            self.requested = Some(key.clone());
        }
        if let Some(error) = worker.start().err().or_else(|| worker.take_error()) {
            self.stop();
            return Err(error);
        }
        if let Some(bounds) = worker.take() {
            let view = bounds.fit(size[0], size[1]);
            self.cached = Some((key, bounds, view));
            self.stop();
            return Ok(Some(view));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(32));
        Ok(None)
    }
}

/// A moving view transforms the current picture immediately. Ask for the new
/// clipping area once the gesture settles, or periodically during a long drag.
#[derive(Clone, Default)]
pub(super) struct Motion(Option<(f64, f64, View)>);

impl Motion {
    pub(super) fn pending(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn defer(&mut self, now: f64, view: View, navigating: bool) -> bool {
        if !navigating && !self.pending() {
            return false;
        }
        let (first, changed, last) = self.0.get_or_insert((now, now, view));
        if *last != view {
            *last = view;
            *changed = now;
        }
        if now >= *first && now - *first < 0.6 && now - *changed < 0.09 {
            return true;
        }
        self.0 = None;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::super::PlanCache;
    use super::*;
    use openarchistudio_core::engine::Session;

    fn walls() -> (Arc<Model>, Id) {
        let mut s = Session::new();
        s.script(r#"wall {"points":[[5000,3500],[7500,3500]]}"#).unwrap();
        let level = s.model.levels()[0].0;
        (Arc::clone(&s.model), level)
    }

    #[test]
    fn plan_frame_reuses_exact_extents_across_resizes_only_for_the_same_model_and_view() {
        let (model, level) = walls();
        let size = [800, 420];
        let key = Key::new(&model, level, false);
        let view = render::plan_fit(&model, level, size[0], size[1], false);
        let bounds = fit((Arc::clone(&model), key.clone()), &Cancel::default()).unwrap();
        assert!(bounds.fit(size[0], size[1]) == view);
        assert!(!key.same(&Key::new(&model, level, true)));
        assert!(!key.same(&Key::new(&Arc::new((*model).clone()), level, false)));
        let mut fits = Fits { cached: Some((key, bounds, view)), ..Default::default() };
        let ctx = egui::Context::default();
        for [w, h] in [[800, 421], [843, 368], [520, 800]] {
            assert!(fits.request(&ctx, &model, level, false, [w, h]).unwrap() == Some(render::plan_fit(&model, level, w, h, false)));
            assert!(!fits.pending() && fits.worker.is_none());
        }
        assert!(fits.request(&egui::Context::default(), &model, level, false, size).unwrap() == Some(view));
        assert!(!fits.pending() && fits.worker.is_none());
        assert!(fits.fitted(&model, level, false, view));
        assert!(fits.whole_at(level, false, view));
        assert!(!fits.whole_at(level, true, view));
        assert!(!fits.whole_at(level, false, View { scale: view.scale * 2., ..view }));
        assert!(!fits.fitted(&model, level, false, View { scale: view.scale * 2., ..view }));
        assert!(!fits.fitted(&Arc::new((*model).clone()), level, false, view));
        let (drawing, _) = render::draw_fitted_kept(&model, level, view, false, None);
        let kept = crate::canvas::Owners::from_complete(&drawing);
        let expected = crate::canvas::Owners::draw(&model, level, false);
        assert_eq!(kept.ids(), expected.ids());
        assert!(!kept.ids().is_empty());
    }

    #[test]
    fn plan_frame_draws_at_the_final_bar_height_and_reuses_it_on_explicit_fit() {
        let (model, level) = walls();
        let mut out = egui::Context::default().run_ui(Default::default(), |ui| {
            let ctx = ui.ctx();
            let look = crate::retained::Look::now(ctx, ui.painter(), egui::Pos2::ZERO, None, false);
            let mut cache = PlanCache::default();
            let key = Key::new(&model, level, false);
            let bounds = fit((Arc::clone(&model), key.clone()), &Cancel::default()).unwrap();
            let first = bounds.fit(800, 420);
            cache.framing.cached = Some((key, bounds, first));
            cache.framing.show_controls();
            assert!(cache.busy());
            assert!(cache.moving(ctx, &model, level, first, false, None, look, false).is_none());
            assert!(cache.framing.after_controls(&model, level, false, Some(first), [800, 420]).is_none());
            assert!(cache.busy());
            assert!(cache.moving(ctx, &model, level, first, false, None, look, false).is_none());
            assert!(cache.shown.is_none() && cache.work.0.is_none());
            let final_view = cache.framing.after_controls(&model, level, false, Some(first), [800, 380]).unwrap();
            assert!(final_view == render::plan_fit(&model, level, 800, 380, false));
            let drawn = cache.moving(ctx, &model, level, final_view, false, None, look, false).unwrap();
            assert!(!cache.busy());

            // Zoom to Fit hides the controls for one frame. Their shorter height
            // must neither enqueue another drawing nor replace the one on screen.
            let again = cache.framing.request(ctx, &model, level, false, [800, 380]).unwrap().unwrap();
            cache.framing.show_controls();
            assert!(cache.framing.after_controls(&model, level, false, Some(again), [800, 420]).is_none());
            let transient = View { height: 420, ..again };
            let held = cache.moving(ctx, &model, level, transient, false, None, look, false).unwrap();
            assert!(Arc::ptr_eq(&drawn, &held) && cache.work.0.is_none());
            let settled = cache.framing.after_controls(&model, level, false, Some(transient), [800, 380]).unwrap();
            let held = cache.moving(ctx, &model, level, settled, false, None, look, false).unwrap();
            assert!(Arc::ptr_eq(&drawn, &held) && cache.work.0.is_none() && !cache.busy());
        });
        out.textures_delta.clear();
    }

    #[test]
    fn plan_frame_dock_resize_keeps_the_same_drawing_and_moves_its_hits() {
        use super::super::{Shown, fits_drawing};
        let (model, level) = walls();
        let initial = render::plan_fit(&model, level, 1208, 749, false);
        let mut cache = PlanCache::default();
        let first = cache.drawing(&model, level, initial, false);
        let middle = openarchistudio_core::geom::P2(6250., 3500.);
        let first_hits = first.pick_all_kept(initial.px(middle), 6.);
        assert!(!first_hits.is_empty());
        let mut out = egui::Context::default().run_ui(Default::default(), |ui| {
            let ctx = ui.ctx();
            let look = crate::retained::Look::now(ctx, ui.painter(), egui::Pos2::ZERO, None, false);
            for (width, height) in [(1129, 749), (1175, 725), (1325, 800), (1208, 749)] {
                let view = View { width, height, ..initial };
                let d = cache.moving(ctx, &model, level, view, false, None, look, false).unwrap();
                assert!(Arc::ptr_eq(&d, &first) && cache.work.0.is_none() && !cache.busy());
                assert!(Arc::ptr_eq(&cache.drawing(&model, level, view, false), &first));
                let at = egui::pos2(130., 77.);
                let shown = Shown::new(d, view, at);
                assert_eq!(shown.pick_all(view.px(middle), 6.), first_hits);
                assert!(shown.place.pos(initial.px(middle)).distance(at + egui::Vec2::from(view.px(middle))) < 0.001);
            }
        });
        out.textures_delta.clear();
        assert!(!fits_drawing(&first, View { width: 2600, ..initial }));
        for angle in [0., 35., 90.] {
            let frame = View { angle, ..initial };
            let source = cache.drawing(&model, level, frame, false);
            let mut last = frame;
            for step in 1..=4 {
                let centre = frame.mm((604. + step as f32 * 40., 374.5 - step as f32 * 20.));
                last = View { cx: centre.0, cy: centre.1, ..frame };
                let d = cache.drawing(&model, level, last, false);
                assert!(Arc::ptr_eq(&d, &source));
                let shown = Shown::new(d, last, egui::Pos2::ZERO);
                assert_eq!(shown.pick_all(last.px(middle), 6.), first_hits);
                assert!(shown.place.pos(frame.px(middle)).distance(egui::Pos2::from(last.px(middle))) < 0.001);
            }
            let centre = last.mm((684., 374.5));
            let beyond = View { cx: centre.0, cy: centre.1, ..last };
            assert!(!fits_drawing(&source, beyond));
            assert!(!Arc::ptr_eq(&source, &cache.drawing(&model, level, beyond, false)));
        }
        assert!(!fits_drawing(&first, View { angle: 90., ..initial }));
        assert!(!fits_drawing(&first, View { scale: initial.scale * 1.2, ..initial }));
    }

    #[test]
    fn plan_frame_edits_after_a_resize_keep_only_drawing_data_that_still_applies() {
        use openarchistudio_core::model::Element;
        let mut s = Session::new();
        s.script(
            r#"wall {"points":[[0,0],[6000,0]]}
            door {"at":[2500,0],"type":"Single 800 x 2100","mark":"A"}"#,
        )
        .unwrap();
        let door = s.model.elements.iter().find_map(|(&id, e)| matches!(e, Element::Door(_)).then_some(id)).unwrap();
        let level = s.model.levels()[0].0;
        let view = render::plan_fit(&s.model, level, 900, 600, false);
        let mut cache = PlanCache::default();
        let first = cache.drawing(&s.model, level, view, false);
        cache.remember_plan(&s.model, level, false, crate::canvas::Owners::draw(&s.model, level, false));
        let ids = cache.cached_owners(&s.model, level, false).unwrap();
        let narrow = View { width: 820, ..view };
        assert!(Arc::ptr_eq(&first, &cache.drawing(&s.model, level, narrow, false)));
        s.execute("modify", &serde_json::json!({"id":door, "mark":"B"})).unwrap();
        assert!(Arc::ptr_eq(&first, &cache.drawing(&s.model, level, narrow, false)));
        assert!(Arc::ptr_eq(&ids, &cache.cached_owners(&s.model, level, false).unwrap()));
        s.execute("move", &serde_json::json!({"ids":[door],"by":[100,0]})).unwrap();
        let next = cache.drawing(&s.model, level, narrow, false);
        assert!(!Arc::ptr_eq(&first, &next) && next.view == view);
        assert!(cache.cached_owners(&s.model, level, false).is_none());
        let exact = render::draw_near(&s.model, level, view);
        assert!(render::rgba(&next, None).unwrap() == render::rgba(&exact, None).unwrap());
    }

    #[test]
    fn plan_frame_controls_yield_to_navigation_an_edit_and_leaving_the_view() {
        let (model, level) = walls();
        let mut cache = PlanCache::default();
        let key = Key::new(&model, level, false);
        let bounds = fit((Arc::clone(&model), key.clone()), &Cancel::default()).unwrap();
        let view = bounds.fit(800, 420);
        cache.framing.cached = Some((key, bounds, view));
        let edited = Arc::new((*model).clone());
        for (m, current) in [(&model, View { cx: view.cx + 1., ..view }), (&edited, view)] {
            cache.framing.show_controls();
            assert!(cache.framing.after_controls(&model, level, false, Some(view), [800, 420]).is_none());
            assert!(cache.framing.after_controls(m, level, false, Some(current), [800, 380]).is_none());
            assert!(!cache.busy());
        }
        cache.framing.show_controls();
        cache.suspend();
        assert!(!cache.busy());
    }

    #[test]
    fn plan_frame_restores_the_matching_revision_on_undo_and_redo() {
        let (model, level) = walls();
        let mut cache = PlanCache::default();
        let view = render::plan_fit(&model, level, 800, 420, false);
        let first = cache.drawing(&model, level, view, false);
        let next = Arc::new((*model).clone());
        let edited = cache.drawing(&next, level, view, false);
        assert!(!Arc::ptr_eq(&first, &edited));
        assert!(Arc::ptr_eq(&cache.drawing(&model, level, view, false), &first));
        assert!(Arc::ptr_eq(&cache.drawing(&next, level, view, false), &edited));
        assert!(!Arc::ptr_eq(&cache.drawing(&model, level, view, true), &first));
    }

    #[test]
    fn plan_frame_reuses_only_a_complete_drawing_for_an_edit() {
        let (model, level) = walls();
        let mut cache = PlanCache::default();
        let view = render::plan_fit(&model, level, 800, 420, false);
        cache.drawing(&model, level, view, false);
        assert!(cache.before(level, view, true, 0).is_none());
        let outside = View { cx: view.mm((534., 210.)).0, ..view };
        assert!(cache.before(level, view, false, 1).is_none());
        cache.partial = true;
        assert!(cache.before(level, view, false, 0).is_none());
        cache.partial = false;
        let shifted = View { cx: view.cx + 1., ..view };
        assert_eq!(cache.before(level, shifted, false, 0).unwrap().0, view);
        assert!(cache.before(level, view, false, 0).is_none());
        // One past what it covers is drawn whole, at its own view, from what the drawing before knows of the model.
        cache = PlanCache::default();
        cache.drawing(&model, level, view, false);
        assert_eq!(cache.before(level, outside, false, 0).unwrap().0, outside);
    }

    /// Two edits in a row, the second while a worker draws the plan after the first: the plan is drawn again from what the worker
    /// made, not whole, though the view moves on from the plan of neither.
    #[test]
    fn plan_frame_an_edit_during_a_redraw_is_drawn_again_from_what_the_worker_made() {
        let mut s = Session::new();
        s.script(r#"wall {"points":[[0,0],[6000,0]]}"#).unwrap();
        for k in 0..1100 {
            s.execute("text", &serde_json::json!({"text": "x", "at": [k * 10, 5000]})).unwrap();
        }
        let level = s.model.levels()[0].0;
        let wall = s.model.elements.iter().find_map(|(&id, e)| (e.category() == "wall").then_some(id)).unwrap();
        let view = render::plan_fit(&s.model, level, 800, 420, false);
        let mut cache = PlanCache::default();
        let mut out = egui::Context::default().run_ui(Default::default(), |ui| {
            let ctx = ui.ctx();
            let look = crate::retained::Look::now(ctx, ui.painter(), egui::Pos2::ZERO, None, false);
            let settle = |cache: &mut PlanCache, model: &Arc<Model>| {
                for _ in 0..3000 {
                    if let Some(d) = cache.moving(ctx, model, level, view, false, None, look, false)
                        && !cache.busy()
                    {
                        return d;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                panic!("the worker never came");
            };
            settle(&mut cache, &s.model);
            for step in 0..3 {
                s.execute("move", &serde_json::json!({"ids": [wall], "by": [0, 100]})).unwrap();
                // Asked for, and another edit before it is taken.
                assert!(cache.moving(ctx, &s.model, level, view, false, None, look, false).is_none(), "{step}: not the plan of the edit");
                s.execute("move", &serde_json::json!({"ids": [wall], "by": [100, 0]})).unwrap();
                let d = settle(&mut cache, &s.model);
                assert!(cache.kept.0.as_ref().is_some_and(|k| k.again), "{step}: drawn whole");
                let exact = render::draw_near(&s.model, level, view);
                assert!(render::rgba(&d, None).unwrap() == render::rgba(&exact, None).unwrap());
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn plan_frame_combines_a_gesture_and_limits_the_delay_for_a_long_pan() {
        let (model, level) = walls();
        let mut view = render::plan_fit(&model, level, 800, 420, false);
        let mut cache = PlanCache::default();
        assert!(!cache.motion.defer(0., view, false));
        for step in 0..15 {
            view.cx += 1.;
            assert!(cache.motion.defer(0.02 * f64::from(step), view, true));
        }
        assert!(cache.busy());
        assert!(cache.motion.defer(0.32, view, false));
        assert!(!cache.motion.defer(0.4, view, false));
        assert!(!cache.busy());
        assert!(cache.motion.defer(1., view, true));
        view.cx += 10.;
        assert!(!cache.motion.defer(1.61, view, true));
        assert!(cache.motion.defer(2., view, true));
        cache.suspend();
        assert!(!cache.busy());
    }
}
