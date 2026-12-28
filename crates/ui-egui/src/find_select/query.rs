//! Compute visibility and evaluate criteria away from the render thread.
use super::*;
use crate::{canvas::Owners, view_worker::Latest};
use openarchistudio_core::view3d::{Caps, P3, Scene, cross, dot, sub};
use openarchistudio_core::{graphics, render, schedule};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Add,
    Remove,
    Values(usize),
}

struct Job {
    model: Arc<Model>,
    visible: Arc<Model>,
    sheet: Sheet,
    view: Option<Id>,
    paper: Option<Arc<render::Drawing>>,
    scene: Option<(Arc<Scene>, Option<Arc<Caps>>)>,
    plan: Option<Arc<BTreeSet<Id>>>,
    schedule: Option<(Option<Id>, openarchistudio_core::model::Schedule)>,
    region: Option<(Arc<BTreeSet<Id>>, Area)>,
    criteria: Criteria,
    action: Action,
}

enum Found {
    Values(Vec<String>),
    Ids(Vec<Id>),
}
struct ResultSet {
    result: Result<Found, String>,
    plan: Option<Owners>,
}

pub(super) struct Worker {
    scene: Option<(Weak<Scene>, Option<Weak<Caps>>)>,
    model: Weak<Model>,
    visible: Weak<Model>,
    sheet: Sheet,
    view: Option<Id>,
    action: Action,
    run: Latest<Job, ResultSet>,
}

/// The triangle and the section box must overlap on each separating
/// axis: face normals and the cross products of their edges. A triangle
/// can pass through a small box without a single vertex inside it.
pub(crate) fn reaches(p: [P3; 3], (lo, hi): (P3, P3)) -> bool {
    if p.iter().any(|q| (0..3).all(|i| (lo[i]..=hi[i]).contains(&q[i]))) {
        return true;
    }
    if (0..3).any(|i| p.iter().all(|q| q[i] < lo[i]) || p.iter().all(|q| q[i] > hi[i])) {
        return false;
    }
    let mid = std::array::from_fn(|i| (hi[i] + lo[i]) * 0.5);
    let points = p.map(|q| sub(q, mid));
    let half = sub(hi, mid);
    let overlaps = |n: P3| {
        let r = dot(n.map(f64::abs), half);
        let t = points.map(|q| dot(n, q));
        !t.iter().all(|&x| x > r) && !t.iter().all(|&x| x < -r)
    };
    let edges = [sub(p[1], p[0]), sub(p[2], p[1]), sub(p[0], p[2])];
    overlaps(cross(edges[0], edges[1]))
        && edges.into_iter().all(|e| [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].into_iter().all(|a| overlaps(cross(e, a))))
}

/// Search the entire view, irrespective of zoom and occlusion, just as
/// a plan query does. Hidden parts and geometry outside its cut do not count.
pub(crate) fn scene_ids(scene: &Scene, caps: Option<&Caps>, look: &graphics::Look, cancel: &crate::view_worker::Cancel) -> Vec<Id> {
    let cut = look.section_box();
    let mut ids = Vec::new();
    for (scene, span) in scene.runs() {
        if cancel.cancelled() {
            return vec![];
        }
        if !look.shows(span.id) || cut.is_some_and(|b| !span.bounds_overlap(b)) {
            continue;
        }
        for i in span.at.clone() {
            if i.is_multiple_of(512) && cancel.cancelled() {
                return vec![];
            }
            if scene.tris.get(i).is_some_and(|t| t.seen_in(look) && cut.is_none_or(|b| reaches(t.p, b))) {
                ids.push(span.id);
                break;
            }
        }
    }
    // A cut can lie entirely inside a solid, showing only its cap.
    if let Some(caps) = caps.filter(|_| cut.is_some()) {
        for tri in &caps.tris {
            if cancel.cancelled() {
                return vec![];
            }
            if ids.last() != Some(&tri.owner) && look.shows(tri.owner) {
                ids.push(tri.owner);
            }
        }
    }
    ids
}

fn evaluate(job: Job, cancel: &crate::view_worker::Cancel) -> Option<ResultSet> {
    let mut plan = None;
    let search = || -> Result<Found, String> {
        let m = &job.model;
        let v = &job.visible;
        let candidates: Vec<Id> = if let Some(sc) = job.schedule {
            schedule::table_kept(m, sc.0, &sc.1)?.ids.iter().flatten().copied().collect()
        } else if let Some(page) = job.paper {
            page.owners.iter().flatten().copied().collect()
        } else {
            match job.sheet {
                Sheet::Plan(level) | Sheet::Ceiling(level) => {
                    let ids = job.plan.unwrap_or_else(|| {
                        let full = Owners::draw(v, level, matches!(job.sheet, Sheet::Ceiling(_)));
                        let ids = full.ids();
                        plan = Some(full);
                        ids
                    });
                    ids.iter().copied().collect()
                }
                Sheet::View3D => {
                    let look = graphics::Look::of_3d_view(v, job.view);
                    let Some((scene, caps)) = job.scene else { return Err(t("Wait for the view to finish drawing").to_owned()) };
                    scene_ids(&scene, caps.as_deref(), &look, cancel)
                }
                Sheet::Section(id) => {
                    let view = render::section_fit(v, id, 1600, 1000);
                    let seen = render::section_picture(v, id, view, &[]).map(|p| p.shows()).unwrap_or_default();
                    render::section(v, id, view).owners.into_iter().flatten().chain(seen).collect()
                }
                _ => return Err(t("Wait for the view to finish drawing").to_owned()),
            }
        };
        if cancel.cancelled() {
            return Ok(Found::Ids(vec![]));
        }
        let ids: Vec<_> = candidates
            .into_iter()
            .filter(|&id| m.elements.contains_key(id) && job.view.is_none_or(|view| v.layer_visible(view, id)))
            .filter(|id| job.region.as_ref().is_none_or(|(region, side)| region.contains(id) == (*side == Area::Inside)))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if let Action::Values(index) = job.action {
            let rule = &job.criteria.rules[index];
            let types: Vec<_> = job.criteria.rules.iter().filter(|r| r.field == "Category").cloned().collect();
            let ids = if !types.is_empty() && job.criteria.mode != MatchMode::Any {
                selection::matching(m, &ids, &Criteria { mode: job.criteria.mode, rules: types })?
            } else {
                ids
            };
            Ok(Found::Values(selection::choices(m, &ids, &rule.field)))
        } else {
            selection::matching(m, &ids, &job.criteria).map(Found::Ids)
        }
    };
    let result = search();
    (!cancel.cancelled()).then_some(ResultSet { result, plan })
}

impl Palette {
    pub(super) fn request(&mut self, app: &mut BimApp, ctx: &Context, action: Action) {
        let sheet = app.sheet;
        let view = app.layer_id();
        let model = app.session.model.clone();
        let visible = app.view_model();
        let plan = match sheet {
            Sheet::Plan(id) | Sheet::Ceiling(id) => app.canvas.drawing.cached_owners(&visible, id, matches!(sheet, Sheet::Ceiling(_))),
            _ => None,
        };
        let paper = match sheet {
            Sheet::Paper(id) => app.paper.owners(&model, id),
            Sheet::View3D => app.vector_document().and_then(|id| app.paper.owners(&model, id)),
            _ => None,
        };
        if (matches!(sheet, Sheet::Paper(_)) || sheet == Sheet::View3D && app.vector_document().is_some()) && paper.is_none() {
            self.message = t("Wait for the view to finish drawing").into();
            return;
        }
        let scene = if sheet == Sheet::View3D && paper.is_none() {
            let Some(seen) = app.orbit.selection_scene(&visible, view) else {
                self.message = t("Wait for the view to finish drawing").into();
                return;
            };
            Some(seen)
        } else {
            None
        };
        let key = scene.as_ref().map(|(s, c)| (Arc::downgrade(s), c.as_ref().map(Arc::downgrade)));
        let wake = ctx.clone();
        let run = Latest::new(evaluate, move || wake.request_repaint());
        let task = Worker { scene: key, model: Arc::downgrade(&model), visible: Arc::downgrade(&visible), sheet, view, action, run };
        task.run.request(Job {
            model,
            visible,
            sheet,
            view,
            paper,
            scene,
            plan,
            schedule: app.shown_schedule(),
            region: app.active_find_region().zip(self.area),
            criteria: self.criteria.clone(),
            action,
        });
        self.message.clear();
        self.task = Some(task);
        ctx.request_repaint();
    }

    pub(super) fn poll(&mut self, app: &mut BimApp, ctx: &Context) {
        let Some(job) = self.task.take() else { return };
        if job.sheet != app.sheet
            || job.view != app.layer_id()
            || !job.model.ptr_eq(&Arc::downgrade(&app.session.model))
            || !job.visible.ptr_eq(&Arc::downgrade(&app.view_model()))
            || job.scene.as_ref().is_some_and(|(scene, caps)| {
                let Some(visible) = job.visible.upgrade() else { return true };
                app.orbit.selection_scene(&visible, job.view).is_none_or(|(s, c)| {
                    scene.as_ptr() != Arc::as_ptr(&s) || caps.as_ref().map(Weak::as_ptr) != c.as_ref().map(Arc::as_ptr)
                })
            })
        {
            self.message = t("The view changed. Run the search again.").into();
            return;
        }
        if let Some(e) = job.run.start().err().or_else(|| job.run.take_error()) {
            self.message = e;
            return;
        }
        let Some(done) = job.run.take() else {
            self.task = Some(job);
            ctx.request_repaint_after(std::time::Duration::from_millis(32));
            return;
        };
        if let Some(plan) = done.plan
            && let Sheet::Plan(level) | Sheet::Ceiling(level) = job.sheet
            && let Some(v) = job.visible.upgrade()
        {
            app.canvas.drawing.remember_plan(&v, level, matches!(job.sheet, Sheet::Ceiling(_)), plan);
        }
        match done.result {
            Ok(Found::Ids(ids)) => {
                self.message = format!("{} {}", t("Matches"), ids.len());
                if !ids.is_empty() {
                    let add = job.action == Action::Add;
                    let mut ids = ids;
                    if let Some(scope) = app.session.group_scope() {
                        ids.retain(|&id| scope.editable(id));
                    }
                    app.merge_selection(ids, Modifiers { command: add, shift: !add, ..Default::default() });
                }
            }
            Ok(Found::Values(values)) => {
                if let Action::Values(index) = job.action {
                    self.choice_view = Some((job.sheet, job.view, job.visible));
                    self.menu = Some(index);
                    self.choices = values;
                    self.search.clear();
                    self.focus_search = true;
                }
            }
            Err(e) => self.message = e,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_select_value_list_respects_type_logic_and_copy_replaces_an_old_mark() {
        let mut s = openarchistudio_core::engine::Session::new();
        s.script(
            r#"wall {"points":[[0,0],[6000,0]]}
            floor {"boundary":[[0,0],[6000,0],[6000,3000],[0,3000]]}"#,
        )
        .unwrap();
        let m = Arc::clone(&s.model);
        let id = |category| m.elements.iter().find(|(_, e)| e.category() == category).map(|(i, _)| *i).unwrap();
        let wall = id("wall");
        let floor = id("floor");
        let level = id("level");
        let mut app = BimApp::new(s);
        app.open_find_select();
        let p = app.find_select.as_mut().unwrap();
        p.criteria.rules.push(rule("Mark", "old"));
        p.copy(&m, wall);
        assert_eq!(p.criteria.rules[0].value, "wall");
        assert_ne!(p.criteria.rules[1].value, "old");
        assert_eq!(selection::matching(&m, &[wall, floor], &p.criteria).unwrap(), [wall]);
        let choices = |mode| {
            let job = Job {
                model: m.clone(),
                visible: m.clone(),
                sheet: Sheet::Plan(level),
                view: Some(level),
                paper: None,
                scene: None,
                plan: Some(Arc::new(BTreeSet::from([wall, floor]))),
                schedule: None,
                region: None,
                criteria: Criteria { mode, rules: vec![rule("Category", "3d"), rule("Category", "wall"), rule("ID", "")] },
                action: Action::Values(2),
            };
            let Found::Values(values) = evaluate(job, &crate::view_worker::Cancel::default()).unwrap().result.unwrap() else {
                panic!("a value lookup returned element IDs")
            };
            values
        };
        assert_eq!(choices(MatchMode::All), [wall.to_string()]);
        assert_eq!(choices(MatchMode::Auto).len(), 2);
    }

    #[test]
    fn find_select_3d_traces_only_geometry_left_in_the_cut() {
        let b = ([0., 0., 0.], [1., 1., 1.]);
        assert!(reaches([[-5., -5., 0.5], [5., -5., 0.5], [0., 5., 0.5]], b));
        assert!(!reaches([[0., 3., 0.5], [3., 0., 0.5], [4., 4., 0.5]], b));
        let mut s = openarchistudio_core::engine::Session::new();
        s.script(
            r#"wall {"points":[[0,0],[6000,0]]}
            wall {"points":[[0,5000],[6000,5000]]}"#,
        )
        .unwrap();
        let scene = Scene::new(&s.model);
        let look = graphics::Look::of_3d_view(&s.model, None);
        let find = |look: &graphics::Look| {
            scene_ids(&scene, None, look, &crate::view_worker::Cancel::default()).into_iter().collect::<BTreeSet<_>>()
        };
        assert_eq!(find(&look).len(), 2);
        let sliced = look.with_section_box(Some(([1900., -500., 500.], [2000., 500., 1500.])));
        assert_eq!(find(&sliced).len(), 1);
    }
}
