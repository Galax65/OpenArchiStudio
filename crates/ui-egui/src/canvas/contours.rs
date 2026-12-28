//! The action panel of a plan, Archicad's pet palette. It comes up where the pointer rests by a node or an edge; a click there, or on
//! one of its icons, begins an edit, which follows the pointer with no button held; the icons change what the edit does; the next
//! click, or a typed number and Enter, ends it. What an edit makes is the core's (`openarchistudio_core::contour`).
use super::*;
use openarchistudio_core::contour::{Action, Contour, Edit, Edited, Kind, Part};
use openarchistudio_i18n::msg;

/// How near a node and an edge is the pointer's, pixels.
const NODE: f64 = 8.0;
const EDGE: f64 = 7.0;
/// How long the pointer rests by a part of what is selected, or of what is not, before the panel comes up, seconds.
const REST: f64 = 0.15;
const REST_BESIDE: f64 = 0.6;
/// How long the pointer is away before the panel goes, seconds, and how near the panel it isn't away, pixels.
const LEAVE: f64 = 0.4;
const BESIDE: f32 = 26.0;
/// How far an edit's pointer gets from the panel before the panel comes along, pixels: nearer, it stands still to be reached.
const TETHER: f32 = 110.0;
/// A second click this near the first, with nothing between, is no edit but a double click, pixels.
const STILL: f32 = 4.0;
/// The most elements selected whose contours are looked at.
const MOST: usize = 32;

/// A node or an edge of an element, in a plan.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    id: Id,
    part: Part,
    /// Which of its contour's edges it is, for one on an edge.
    edge: Option<usize>,
    /// Whether the element is edited by its contour; one that isn't is moved, turned and copied by its nodes.
    contour: bool,
}

impl Spot {
    /// Whether it is the same part of the same element: an edge is, wherever along it.
    fn same(&self, other: &Spot) -> bool {
        self.id == other.id && self.edge == other.edge && (self.edge.is_some() || self.part == other.part)
    }
}

/// An edit begun: it goes where the pointer does until it is ended.
struct Editing {
    spot: Spot,
    key: Id,
    contour: Arc<Contour>,
    action: Action,
    /// Every corner of the outline, for a rounding or a cut.
    all: bool,
    /// Begun by a press still held, which its release ends.
    held: bool,
    /// Where on the screen it began.
    from: Pos2,
    to: P2,
    made: Result<Edited, String>,
}

/// The panel by a part the pointer rested at.
struct Panel {
    spot: Spot,
    /// Its corner on the screen.
    at: Pos2,
}

/// Every contour looked at, of one model.
type Looked = (Weak<Model>, HashMap<Id, Option<Arc<Contour>>>);

#[derive(Default)]
pub(super) struct Contours {
    looked: Option<Looked>,
    /// What the pointer is by, and since when.
    rest: Option<(Spot, f64)>,
    /// The element under the pointer that isn't selected, and since when.
    over: Option<(Id, f64)>,
    panel: Option<Panel>,
    /// Since when the pointer has been away from the panel.
    away: Option<f64>,
    edit: Option<Editing>,
    /// Where the panel was drawn.
    bounds: Option<Rect>,
    /// What was last done at a node and at an edge, which the next click does first.
    node: Option<Action>,
    edge: Option<Action>,
}

impl Contours {
    fn of(&mut self, m: &Arc<Model>, id: Id) -> Option<Arc<Contour>> {
        let now = Arc::downgrade(m);
        if !self.looked.as_ref().is_some_and(|(was, _)| was.ptr_eq(&now)) {
            self.looked = Some((now, HashMap::new()));
        }
        let (_, looked) = self.looked.as_mut()?;
        looked.entry(id).or_insert_with(|| Contour::of(m, id).map(Arc::new)).clone()
    }

    fn put_away(&mut self) {
        (self.rest, self.over, self.panel, self.away) = (None, None, None, None);
    }
}

fn icon(action: Action) -> (Icon, &'static str) {
    match action {
        Action::MoveNode => (Icon::MoveNode, msg!("Move node")),
        Action::Fillet => (Icon::Fillet, msg!("Round the corner")),
        Action::Chamfer => (Icon::Chamfer, msg!("Cut the corner")),
        Action::RemoveNode => (Icon::DeleteVertex, msg!("Remove node")),
        Action::OffsetEdge => (Icon::OffsetEdge, msg!("Offset edge")),
        Action::AddNode => (Icon::AddVertex, msg!("Insert node")),
        Action::CurveEdge => (Icon::CurveEdge, msg!("Curve edge")),
        Action::StraightenEdge => (Icon::Line, msg!("Straighten edge")),
        Action::OffsetAll => (Icon::OffsetAll, msg!("Offset all edges")),
    }
}

/// What the number by the pointer is.
fn measures(action: Action) -> &'static str {
    match action {
        Action::Fillet | Action::CurveEdge => msg!("Radius"),
        _ => msg!("Distance"),
    }
}

impl BimApp {
    /// Whether a contour's edit follows the pointer, or a morph's in the 3D view, which takes the numbers typed.
    pub(crate) fn editing_contour(&self) -> bool {
        self.canvas.contours.edit.is_some() || self.morph3d.editing()
    }

    /// Escape: a number typed for the edit goes first, then the edit, with nothing changed. A panel that only offers goes as well,
    /// and the key does what else it does.
    pub(crate) fn cancel_contour(&mut self) -> bool {
        if self.morph3d.editing() {
            if self.typed_length.is_empty() {
                self.morph3d.cancel();
            }
            self.clear_typed();
            return true;
        }
        self.morph3d.cancel();
        if self.canvas.contours.edit.is_some() {
            if self.typed_length.is_empty() {
                self.canvas.contours.edit = None;
                self.canvas.contours.put_away();
            }
            self.clear_typed();
            return true;
        }
        self.canvas.contours.panel = None;
        false
    }

    /// Enter: the edit ends where the pointer is, by the number typed.
    pub(crate) fn enter_contour(&mut self) -> bool {
        match self.canvas.contours.edit.take() {
            Some(edit) => {
                self.finish_reshape(edit);
                true
            }
            None => self.enter_shaping(),
        }
    }

    /// F, or Shift+F: the edit does the panel's next thing, or the one before.
    pub(crate) fn next_contour_action(&mut self, back: bool) {
        let Some(edit) = self.canvas.contours.edit.as_ref() else { return self.next_shaping(back) };
        let actions: Vec<Action> = edit.contour.actions(edit.spot.part).into_iter().filter(|a| !a.at_once()).collect();
        let Some(i) = actions.iter().position(|a| *a == edit.action) else { return };
        let n = actions.len();
        if let Some(action) = actions.get(if back { i + n - 1 } else { i + 1 } % n) {
            self.set_contour_action(*action);
        }
    }

    /// Where the panel is, for what is drawn by the pointer to keep off it.
    pub(crate) fn contour_bounds(&self) -> Option<Rect> {
        self.canvas.contours.bounds
    }

    /// Whether element `id` may be edited by its parts here: not pinned, nor held by a group.
    pub(crate) fn free_to_edit(&self, id: Id) -> bool {
        let m = &self.session.model;
        !m.is_pinned(id)
            && (self.group_suspended || m.selection_group(id).is_none())
            && openarchistudio_core::groups::held(m, &[id], self.session.group_scope().as_ref()).is_none()
    }

    /// The node or edge the pointer is by at pixel `q`: of what is selected, else of `beside`, an element that isn't.
    fn contour_spot(&mut self, m: &Arc<Model>, view: &View, q: (f32, f32), nodes: &[(Id, P2)], beside: Option<Id>) -> Option<Spot> {
        let at = view.mm(q);
        let px = |p: P2| p.dist(at) * view.scale;
        let mut ids: Vec<Id> = if self.selection.len() <= MOST { self.selection.clone() } else { Vec::new() };
        ids.extend(beside);
        ids.retain(|id| self.free_to_edit(*id));
        let shapes: Vec<(Id, Arc<Contour>)> = ids.iter().filter_map(|&id| Some((id, self.canvas.contours.of(m, id)?))).collect();
        let node = shapes
            .iter()
            .flat_map(|(id, c)| c.nodes().into_iter().map(|p| (*id, p)))
            .filter(|(_, p)| px(*p) <= NODE)
            .min_by(|a, b| px(a.1).total_cmp(&px(b.1)));
        if let Some((id, p)) = node {
            return Some(Spot { id, part: Part::Node(p), edge: None, contour: true });
        }
        // An object, a door or a window by its own nodes.
        if let Some((id, p)) = guides::near_node(nodes, view, q).filter(|(id, _)| ids.contains(id) && !shapes.iter().any(|(s, _)| s == id))
        {
            return Some(Spot { id, part: Part::Node(p), edge: None, contour: false });
        }
        shapes
            .iter()
            .filter_map(|(id, c)| c.edge_near(at, EDGE / view.scale).map(|(edge, p)| (*id, edge, p)))
            .min_by(|a, b| px(a.2).total_cmp(&px(b.2)))
            .map(|(id, edge, p)| Spot { id, part: Part::Edge(p), edge: Some(edge), contour: true })
    }

    /// This frame's part in it: true while an edit, or the click that began or ended one, has the pointer.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn contour_controls(
        &mut self,
        ui: &Ui,
        response: &Response,
        view: &View,
        (level, key): (Id, Id),
        nodes: &[(Id, P2)],
        hovered: Option<Id>,
        ready: bool,
    ) -> bool {
        if !ready || self.tool != Tool::Modify {
            self.canvas.contours.edit = None;
            self.canvas.contours.put_away();
            return false;
        }
        let model = Arc::clone(&self.session.model);
        let rect = self.canvas.rect;
        let local = |p: Pos2| (p.x - rect.left(), p.y - rect.top());
        if let Some(edit) = self.canvas.contours.edit.take() {
            return self.go_on_with_contour(ui, response, view, (level, key), &model, edit);
        }
        let (now, down, at) = ui.input(|i| (i.time, i.pointer.any_down(), i.pointer.latest_pos()));
        // A press on a node held and moved is the same edit, ended where it is let go.
        if response.drag_started_by(PointerButton::Primary)
            && !click_modifiers(ui).any()
            && self.canvas.grip.is_none()
            && self.drawing.grip.is_none()
            // Several selected are moved together by a node of one.
            && self.selection.len() == 1
            && let Some(from) = ui.input(|i| i.pointer.press_origin())
            && let Some(spot) = self.contour_spot(&model, view, local(from), &[], None)
            && matches!(spot.part, Part::Node(_))
        {
            self.begin_reshape(ui.ctx(), key, spot, Action::MoveNode, from, true);
            return true;
        }
        if self.canvas.drag.is_some() || down && response.dragged() {
            self.canvas.contours.put_away();
            return false;
        }
        if let Some(p) = self.clicked_at(response)
            && !click_modifiers(ui).any()
            && !self.over_dimension_control
            && let Some(spot) = self.contour_spot(&model, view, local(p), nodes, None)
        {
            if !spot.contour {
                return false;
            }
            let contour = self.canvas.contours.of(&model, spot.id);
            let can = contour.map(|c| c.actions(spot.part)).unwrap_or_default();
            let last = if spot.edge.is_some() { self.canvas.contours.edge } else { self.canvas.contours.node };
            if let Some(action) = last.filter(|a| can.contains(a)).or_else(|| can.first().copied()) {
                self.begin_reshape(ui.ctx(), key, spot, action, p, false);
                return true;
            }
        }
        self.rest_by_contour(ui, response, view, &model, nodes, hovered, now, at);
        false
    }

    /// The panel comes up where the pointer rests by a part, and goes once it has been away from both a while.
    #[allow(clippy::too_many_arguments)]
    fn rest_by_contour(
        &mut self,
        ui: &Ui,
        response: &Response,
        view: &View,
        model: &Arc<Model>,
        nodes: &[(Id, P2)],
        hovered: Option<Id>,
        now: f64,
        at: Option<Pos2>,
    ) {
        let wait = |seconds: f64| ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(seconds.clamp(0.01, 1.0)));
        let on_view = response.hover_pos();
        // What isn't selected has its contour looked at once the pointer has stayed over it a little.
        let beside = hovered.filter(|id| on_view.is_some() && !self.selection.contains(id));
        let contours = &mut self.canvas.contours;
        match beside {
            Some(id) if contours.over.is_none_or(|(was, _)| was != id) => contours.over = Some((id, now)),
            Some(_) => {}
            None => contours.over = None,
        }
        let stayed = contours.over.filter(|(_, since)| now - since >= REST).map(|(id, _)| id);
        if contours.over.is_some() && stayed.is_none() {
            wait(REST);
        }
        let spot = on_view.and_then(|p| {
            let q = (p.x - self.canvas.rect.left(), p.y - self.canvas.rect.top());
            self.contour_spot(model, view, q, nodes, stayed)
        });
        let selected = spot.is_some_and(|s| self.selection.contains(&s.id));
        let bounds = self.canvas.contours.bounds;
        let contours = &mut self.canvas.contours;
        match (spot, contours.rest.as_mut()) {
            (Some(s), Some((was, _))) if was.same(&s) => *was = s,
            (Some(s), _) => contours.rest = Some((s, now)),
            (None, _) => contours.rest = None,
        }
        if let (Some((spot, since)), Some(p)) = (contours.rest, on_view) {
            let need = if selected { REST } else { REST_BESIDE };
            match contours.panel.as_mut() {
                // Along the edge the panel is of, it keeps its place and takes the point the pointer is at.
                Some(panel) if panel.spot.same(&spot) => panel.spot = spot,
                _ if now - since >= need => {
                    contours.panel = Some(Panel { spot, at: p });
                    contours.bounds = None;
                }
                _ => wait(need - (now - since)),
            }
        }
        let Some(panel) = contours.panel.as_ref() else { return };
        let gone = !model.elements.contains_key(panel.spot.id);
        let near = spot.is_some_and(|s| s.same(&panel.spot))
            || at.is_some_and(|p| bounds.is_none_or(|b| b.expand(BESIDE).contains(p)) || p.distance(panel.at) <= BESIDE);
        if near {
            contours.away = None;
        } else {
            let since = *contours.away.get_or_insert(now);
            wait(LEAVE - (now - since));
            if now - since >= LEAVE {
                contours.put_away();
            }
        }
        if gone {
            contours.put_away();
        }
    }

    /// Begin `action` at `spot`, or do it, when it is done at once.
    fn begin_reshape(&mut self, ctx: &egui::Context, key: Id, spot: Spot, action: Action, at: Pos2, held: bool) {
        let model = Arc::clone(&self.session.model);
        let Some(contour) = self.canvas.contours.of(&model, spot.id) else { return };
        if !self.selection.contains(&spot.id) {
            self.selection = vec![spot.id];
            self.raise_context();
        }
        self.clear_typed();
        self.status = Status::default();
        let made = Ok(Edited { lines: contour.lines.clone(), value: 0.0 });
        let edit = Editing { spot, key, contour, action, all: false, held, from: at, to: spot.part.at(), made };
        if action.at_once() {
            self.finish_reshape(edit);
            return;
        }
        self.canvas.contours.rest = None;
        self.canvas.contours.edit = Some(edit);
        self.remember_contour_action(spot, action);
        ctx.request_repaint();
    }

    fn remember_contour_action(&mut self, spot: Spot, action: Action) {
        if spot.edge.is_some() {
            self.canvas.contours.edge = Some(action);
        } else {
            self.canvas.contours.node = Some(action);
        }
    }

    /// An icon of the panel while an edit is on: the edit goes on, doing that.
    fn set_contour_action(&mut self, action: Action) {
        let Some(mut edit) = self.canvas.contours.edit.take() else { return };
        edit.action = action;
        if action.at_once() {
            self.finish_reshape(edit);
            return;
        }
        self.remember_contour_action(edit.spot, action);
        edit.made = self.reshape_made(&edit);
        self.canvas.contours.edit = Some(edit);
    }

    /// What `edit` makes, with the number typed.
    fn reshape_made(&self, edit: &Editing) -> Result<Edited, String> {
        let (to, value) = self.contour_aim(edit)?;
        edit.contour.edited(&Edit { part: edit.spot.part, action: edit.action, to, value, all: edit.all })
    }

    /// Where `edit` goes and by how much: a number typed is a radius or a distance, and for a node how far along the way to the
    /// pointer.
    fn contour_aim(&self, edit: &Editing) -> Result<(P2, Option<f64>), String> {
        let typed = self.typed_length.trim();
        if typed.is_empty() {
            return Ok((edit.to, None));
        }
        let value = self.session.model.units.parse(typed).filter(|v| *v > 0.0 && *v <= MAX_COORD);
        let value = value.ok_or_else(|| format!("{} {typed}", t(msg!("Not a length:"))))?;
        if matches!(edit.action, Action::MoveNode | Action::AddNode) {
            let from = edit.spot.part.at();
            return Ok((from + (edit.to - from).unit() * value, None));
        }
        Ok((edit.to, Some(value)))
    }

    #[allow(clippy::too_many_arguments)]
    fn go_on_with_contour(
        &mut self,
        ui: &Ui,
        response: &Response,
        view: &View,
        (level, key): (Id, Id),
        model: &Arc<Model>,
        mut edit: Editing,
    ) -> bool {
        // An undo, a command or another view takes the edit's contour from under it.
        let same = self.canvas.contours.of(model, edit.spot.id).is_some_and(|now| *now == *edit.contour);
        if edit.key != key || !same {
            self.canvas.contours.put_away();
            self.clear_typed();
            return false;
        }
        let rect = self.canvas.rect;
        let released = edit.held && response.drag_stopped_by(PointerButton::Primary);
        let click = self.clicked_at(response);
        let at = if released {
            ui.input(|i| {
                i.events.iter().rev().find_map(|e| match e {
                    Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, .. } => Some(*pos),
                    _ => None,
                })
            })
        } else {
            click.or_else(|| ui.input(|i| i.pointer.latest_pos()).filter(|p| edit.held || response.hovered() && rect.contains(*p)))
        };
        if let Some(p) = at {
            let q = (p.x - rect.left(), p.y - rect.top());
            let square = ui.input(|i| i.modifiers.shift) || self.constrain;
            edit.to = self.snap_point_without(model, level, view, q, &[edit.spot.part.at()], square, &[edit.spot.id]);
        }
        edit.made = self.reshape_made(&edit);
        if response.secondary_clicked() {
            self.canvas.contours.put_away();
            self.clear_typed();
            return true;
        }
        if released || click.is_some() {
            // The second click of a double click, where the first was: nothing was meant to change.
            if click.is_some_and(|p| p.distance(edit.from) <= STILL) && self.typed_length.is_empty() {
                self.canvas.contours.put_away();
                return false;
            }
            self.finish_reshape(edit);
            return true;
        }
        if edit.held && !ui.input(|i| i.pointer.primary_down()) {
            self.canvas.contours.put_away();
            return true;
        }
        if edit.held {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        self.canvas.contours.edit = Some(edit);
        true
    }

    /// End `edit`: the model changes as it shows. What can't be made says why, and the edit goes on.
    fn finish_reshape(&mut self, mut edit: Editing) {
        edit.made = self.reshape_made(&edit);
        let aim = self.contour_aim(&edit).and_then(|aim| edit.made.as_ref().map(|_| aim).map_err(Clone::clone));
        let (to, value) = match aim {
            Ok(aim) => aim,
            Err(why) => {
                self.status = Status { text: why, error: true };
                if !edit.held && !edit.action.at_once() {
                    self.canvas.contours.edit = Some(edit);
                }
                return;
            }
        };
        self.canvas.contours.put_away();
        self.clear_typed();
        let still = matches!(edit.action, Action::MoveNode) && to.dist(edit.spot.part.at()) <= TOL;
        if still || !edit.action.at_once() && edit.made.as_ref().is_ok_and(|made| made.value <= TOL) {
            return;
        }
        let mut params = json!({"id": edit.spot.id, "action": edit.action.name(), "to": point(to)});
        params[if edit.spot.edge.is_some() { "edge" } else { "node" }] = point(edit.spot.part.at());
        if let Some(value) = value {
            params["value"] = json!(value);
        }
        if edit.all {
            params["all"] = json!(true);
        }
        self.run("edit_contour", params);
    }

    pub(super) fn paint_contour(&self, p: &Painter, view: &View, rect: Rect) {
        let at = |q: P2| pos(rect.min, view.px(q));
        let run = |curve: &openarchistudio_core::curves::Curve, stroke: Stroke| {
            p.add(Shape::line(curve.points().into_iter().map(at).collect(), stroke));
        };
        let contours = &self.canvas.contours;
        if let Some(edit) = &contours.edit {
            let accent = canvas_pal().accent;
            match &edit.made {
                Ok(made) => made.lines.iter().for_each(|l| run(&l.curve, Stroke::new(2.0, accent))),
                Err(_) => edit.contour.lines.iter().for_each(|l| run(&l.curve, Stroke::new(1.5, pal().error))),
            }
            if matches!(edit.action, Action::MoveNode | Action::AddNode)
                && let Ok((to, _)) = self.contour_aim(edit)
            {
                p.add(Shape::dashed_line(&[at(edit.spot.part.at()), at(to)], Stroke::new(1.0, accent), 5.0, 4.0));
                p.circle(at(to), 4.5, accent, Stroke::new(1.0, canvas_pal().surface));
            }
            let m = &self.session.model;
            let typed = !self.typed_length.is_empty();
            let value = match &edit.made {
                _ if typed => self.typed_length.clone(),
                Ok(made) => m.with_unit(made.value),
                Err(_) => "–".to_owned(),
            };
            let fields = [(t(measures(edit.action)), value.as_str(), typed)];
            tracker::draw(p, at(edit.to), &fields, typed.then_some(0), true, [contours.bounds, self.canvas.badge.get()]);
            return;
        }
        let Some(spot) = contours.panel.as_ref().map(|panel| panel.spot).or(contours.rest.map(|(spot, _)| spot)) else { return };
        let Some((_, looked)) = contours.looked.as_ref() else { return };
        let ink = canvas_pal().accent;
        match (spot.edge, looked.get(&spot.id)) {
            (Some(i), Some(Some(c))) => {
                if let Some(edge) = c.edges().get(i) {
                    run(edge, Stroke::new(3.0, ink));
                }
            }
            _ => {
                p.circle(at(spot.part.at()), 5.0, ink, Stroke::new(1.0, canvas_pal().surface));
            }
        }
    }

    /// The panel itself, over the view.
    pub(crate) fn contour_panel(&mut self, ui: &Ui) {
        // It is a plan's: another view opened takes it away.
        if self.plan_key().is_none() {
            self.canvas.contours.edit = None;
            self.canvas.contours.put_away();
        }
        let shown = match (&self.canvas.contours.edit, &self.canvas.contours.panel) {
            (Some(edit), _) if edit.held => None,
            (Some(edit), panel) => Some((edit.spot, Some(edit.action), panel.as_ref().map_or(edit.from, |p| p.at))),
            (None, Some(panel)) => Some((panel.spot, None, panel.at)),
            (None, None) => None,
        };
        let bounds = self.view_rect;
        let Some((spot, on, at)) = shown.filter(|_| bounds.width() >= 191. && bounds.height() >= 85.) else {
            self.canvas.contours.bounds = None;
            return;
        };
        let model = Arc::clone(&self.session.model);
        let contour = if spot.contour { self.canvas.contours.of(&model, spot.id) } else { None };
        let actions = contour.as_ref().map(|c| c.actions(spot.part)).unwrap_or_default();
        let outline = contour.is_some_and(|c| c.kind == Kind::Sketch);
        let all = self.canvas.contours.edit.as_ref().map(|e| e.all);
        let (mut pick, mut every, mut whole, mut redraw) = (None, false, None, false);
        // Up and to the right of the part, clear of where the pointer goes on; at the view's edge, on the other side of it.
        let size = self.canvas.contours.bounds.map_or(vec2(260., 34.), |b| b.size());
        let corner = pos2(
            if at.x + 18. + size.x > bounds.right() { at.x - 18. - size.x } else { at.x + 18. },
            if at.y - 22. - size.y < bounds.top() { at.y + 22. } else { at.y - 22. - size.y },
        );
        // Once an edit is on, it stays where it is, and comes along when the pointer goes far: behind it, never in its way.
        let corner = match (self.canvas.contours.bounds.filter(|_| on.is_some()), ui.input(|i| i.pointer.latest_pos())) {
            (Some(was), Some(p)) => {
                let away = p - was.clamp(p);
                was.min + away * (1.0 - TETHER / away.length().max(TETHER))
            }
            _ => corner,
        };
        let response = egui::Area::new(egui::Id::new("contour-panel"))
            .order(egui::Order::Middle)
            .constrain_to(bounds)
            .fixed_pos(corner)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).inner_margin(3).fill(pal().surface).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.;
                        for action in &actions {
                            let (icon, name) = icon(*action);
                            if crate::archicad::mode_response(ui, icon, name, on == Some(*action)).clicked() {
                                pick = Some(*action);
                            }
                        }
                        if outline && matches!(on, Some(Action::Fillet | Action::Chamfer)) {
                            every = ui.selectable_label(all == Some(true), t(msg!("All corners"))).clicked();
                        }
                        if !actions.is_empty() {
                            ui.separator();
                        }
                        for (id, icon, name) in [
                            ("cmd.move", Icon::Move, msg!("Move")),
                            ("cmd.rotate", Icon::Rotate, msg!("Rotate")),
                            ("ui.edit.mirror", Icon::MirrorDraw, msg!("Mirror")),
                            ("ui.edit.multiply", Icon::RepeatingDetail, msg!("Multiply selection")),
                        ] {
                            let keys = self.shortcuts.hints(id, 1).join(" ");
                            if crate::archicad::mode_response(ui, icon, name, false).on_hover_text(keys).clicked() {
                                whole = Some(id);
                            }
                        }
                        if outline {
                            redraw = crate::archicad::mode_response(ui, Icon::EditProfile, msg!("Edit Boundary"), false).clicked();
                        }
                    });
                });
            });
        self.canvas.contours.bounds = Some(response.response.rect);
        if every && let Some(mut edit) = self.canvas.contours.edit.take() {
            edit.all = !edit.all;
            edit.made = self.reshape_made(&edit);
            self.canvas.contours.edit = Some(edit);
        }
        if let Some(action) = pick {
            if on.is_some() {
                self.set_contour_action(action);
            } else if let Some(key) = self.plan_key() {
                self.begin_reshape(ui.ctx(), key, spot, action, at, false);
            }
        }
        if whole.is_some() || redraw {
            self.canvas.contours.edit = None;
            self.canvas.contours.put_away();
            self.clear_typed();
            if !self.selection.contains(&spot.id) {
                self.selection = vec![spot.id];
                self.raise_context();
            }
        }
        if redraw {
            self.selection = vec![spot.id];
            self.edit_boundary();
        }
        if let Some(id) = whole {
            self.execute_action(ui.ctx(), id);
            // Moved by the part the panel is of: the next click puts it down.
            if let Tool::Move(from @ None) = &mut self.tool {
                *from = Some(spot.part.at());
            }
        }
    }
}
