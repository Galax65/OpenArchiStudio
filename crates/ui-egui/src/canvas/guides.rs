//! Guide lines belong to a plan view. They are separate from expiring snap references.
use super::*;
use openarchistudio_i18n::msg;

/// A guide line's orange, and its tabs' at the view's edges, on a ground of their own.
pub(crate) const INK: Color32 = Color32::from_rgb(227, 136, 35);

#[derive(Default)]
pub(crate) struct Guides {
    pub hidden: bool,
    pending: Option<(Id, Option<P2>)>,
    lines: BTreeMap<Id, Vec<LineRef>>,
}

#[derive(Clone, Copy)]
struct LineRef {
    at: P2,
    normal: P2,
}

impl LineRef {
    fn distance(self, p: P2) -> f64 {
        (p - self.at).dot(self.normal)
    }

    fn crossing(self, other: Self) -> Option<P2> {
        let d = self.normal.perp();
        let k = d.dot(other.normal);
        (k.abs() > 1e-8).then(|| self.at - d * (other.distance(self.at) / k))
    }
}

impl Guides {
    pub(crate) fn start(&mut self, key: Id) {
        self.hidden = false;
        self.pending = Some((key, None));
    }
    pub(crate) fn cancel(&mut self) -> bool {
        self.pending.take().is_some()
    }
    pub(super) fn placing(&self, key: Id) -> bool {
        self.pending.is_some_and(|(id, _)| id == key)
    }
    pub(super) fn pick(&mut self, key: Id, at: P2) -> bool {
        if let Some((_, Some(start))) = self.pending {
            if start.dist(at) > TOL {
                self.lines.entry(key).or_default().push(LineRef { at: start, normal: (at - start).unit().perp() });
                return self.cancel();
            }
        } else {
            self.pending = Some((key, Some(at)));
        }
        false
    }
    pub(crate) fn clear(&mut self, key: Id) {
        self.lines.remove(&key);
    }

    // A real model vertex wins. Keep Shift locked to its ray even when crossing a guide.
    pub(super) fn snap(&self, key: Id, v: &View, q: (f32, f32), found: Found, square: bool) -> Option<Found> {
        if self.hidden || !matches!(found.kind, Kind::Free | Kind::Angle) {
            return None;
        }
        let lines = self.lines.get(&key)?;
        let p = if square { found.at } else { v.mm(q) };
        let reach = SNAP / v.scale;
        let nearby = || lines.iter().copied().filter(|l| l.distance(p).abs() <= reach);
        let nearest = nearby().min_by(|a, b| a.distance(p).abs().total_cmp(&b.distance(p).abs()))?;
        let crossing = if square {
            let g = found.guide?;
            let (s, c) = g.angle.to_radians().sin_cos();
            nearest.crossing(LineRef { at: g.from, normal: P2(-s, c) })
        } else {
            nearby().filter_map(|l| nearest.crossing(l)).min_by(|a, b| (*a - p).length().total_cmp(&(*b - p).length()))
        }
        .filter(|at| (*at - p).length() <= reach * 1.42);
        if square && crossing.is_none() {
            return None;
        }
        Some(Found {
            at: crossing.unwrap_or_else(|| p - nearest.normal * nearest.distance(p)),
            kind: if crossing.is_some() { Kind::Intersection } else { Kind::Nearest },
            source: None,
            face: None,
            guide: None,
        })
    }

    pub(super) fn paint(&mut self, ui: &mut Ui, rect: Rect, hit_area: Rect, key: Id, view: &View, painter: &Painter) {
        if self.hidden || rect.width() < 80.0 || rect.height() < 80.0 {
            return;
        }
        let ink = INK;
        let cursor = ui.input(|i| i.pointer.latest_pos());
        let world = |p: Pos2| view.mm((p.x - rect.left(), p.y - rect.top()));
        let draw = |line: LineRef| {
            let c = world(rect.center());
            let center = pos(rect.min, view.px(c - line.normal * line.distance(c)));
            let (x, y) = view.along(line.normal.perp());
            let d = vec2(x as f32, y as f32).normalized() * rect.size().length();
            painter.extend(Shape::dashed_line(&[center - d, center + d], Stroke::new(1.0, ink), 8., 4.));
            center
        };
        if let Some((id, Some(at))) = self.pending
            && key == id
            && let Some(pt) = cursor
        {
            let d = world(pt) - at;
            if d.length() > TOL {
                draw(LineRef { at, normal: d.unit().perp() });
            }
        }
        let lines = self.lines.entry(key).or_default();
        let mut remove = None;
        for (i, line) in lines.iter_mut().enumerate() {
            let center = draw(*line);
            let dir = line.normal.perp();
            let (x, y) = view.along(dir);
            let grip = center + vec2(x as f32, y as f32).normalized() * 48.;
            let hit = Rect::from_center_size(grip, vec2(16., 16.)).intersect(hit_area);
            if !hit.is_positive() {
                continue;
            }
            let r = ui
                .interact(hit, ui.id().with(("guide", key, i)), egui::Sense::DRAG)
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(t(msg!("Move the guide or drag it outside to remove it")));
            painter.circle_filled(grip, if r.hovered() { 5. } else { 3. }, ink);
            if let Some(pt) = cursor {
                if r.dragged() {
                    line.at = world(pt);
                }
                if r.drag_stopped() {
                    if rect.contains(pt) {
                        line.at = world(pt);
                    } else {
                        remove = Some(i);
                    }
                }
            }
        }
        if let Some(i) = remove {
            lines.remove(i);
        }
        for (i, base) in [rect.center_top(), rect.center_bottom(), rect.left_center(), rect.right_center()].into_iter().enumerate() {
            let h = i < 2;
            let r = Rect::from_center_size(base, if h { vec2(34., 32.) } else { vec2(32., 34.) }).intersect(rect);
            let response = ui
                .interact(r.intersect(hit_area), ui.id().with(("guide-tab", key, i)), egui::Sense::DRAG)
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(t(msg!("Drag a guide into the plan")));
            painter.rect_filled(r, 3., if response.hovered() { crate::style::pal().select_fill } else { crate::style::pal().border });
            let d = if h { vec2(15., 0.) } else { vec2(0., 15.) };
            painter.extend(Shape::dashed_line(&[r.center() - d, r.center() + d], Stroke::new(1.4, ink), 5., 3.));
            if (response.dragged() || response.drag_stopped())
                && let Some(pt) = cursor
            {
                let normal = (world(base + d) - world(base)).unit().perp();
                let line = LineRef { at: world(pt), normal };
                draw(line);
                if response.drag_stopped() && rect.shrink(16.).contains(pt) {
                    lines.push(line);
                }
            }
        }
    }
}

/// The points are in model coordinates. A new drawing can change visibility
/// even if the project and selection are the same.
#[derive(Default)]
pub(super) struct SelectedNodes {
    model: Weak<Model>,
    drawing: Weak<Drawing>,
    ids: Vec<Id>,
    points: Arc<[(Id, P2)]>,
}

impl SelectedNodes {
    pub(super) fn get(&mut self, model: &Arc<Model>, drawing: &Arc<Drawing>, selection: &[Id]) -> Arc<[(Id, P2)]> {
        if selection.is_empty() || selection.len() > 128 {
            return Arc::default();
        }
        if self.model.as_ptr() != Arc::as_ptr(model) || self.drawing.as_ptr() != Arc::as_ptr(drawing) || self.ids != selection {
            self.model = Arc::downgrade(model);
            self.drawing = Arc::downgrade(drawing);
            self.ids.clear();
            self.ids.extend_from_slice(selection);
            self.points = selected_nodes(model, drawing, selection).into();
        }
        Arc::clone(&self.points)
    }
}

/// Only the indices belong to the preview. The cached drawing supplies
/// its geometry and paint order, including a wall's windows and doors.
#[derive(Default)]
pub(super) struct MovingInk {
    model: Weak<Model>,
    drawing: Weak<Drawing>,
    selection: Vec<Id>,
    prims: Vec<usize>,
    pub(super) count: usize,
}

impl MovingInk {
    pub(super) fn prepare(&mut self, model: &Arc<Model>, drawing: &Arc<Drawing>, selection: &[Id]) {
        if self.model.as_ptr() == Arc::as_ptr(model) && self.drawing.as_ptr() == Arc::as_ptr(drawing) && self.selection == selection {
            return;
        }
        let ids = openarchistudio_core::groups::with_members(model, selection);
        let mut owners: HashSet<_> = ids.iter().copied().collect();
        let mut lookup = None;
        for id in ids.into_iter().filter(|&id| model.wall(id).is_some()) {
            let host = model.guid(id);
            let index = lookup.get_or_insert_with(|| model.lookup());
            owners.extend(
                index
                    .referrers(&host)
                    .filter(|&child| matches!(model.elements.get(child), Some(Element::Door(o) | Element::Window(o)) if o.host == host)),
            );
        }
        self.model = Arc::downgrade(model);
        self.drawing = Arc::downgrade(drawing);
        self.selection.clear();
        self.selection.extend_from_slice(selection);
        self.count = owners.len();
        self.prims.clear();
        self.prims.extend(drawing.owners.iter().enumerate().filter_map(|(i, owner)| owners.contains(owner.as_ref()?).then_some(i)));
    }

    pub(super) fn show(&self, sc: &Scene, f: &dyn Fn(Pos2) -> Pos2) {
        debug_assert!(std::ptr::eq(self.model.as_ptr(), sc.m) && std::ptr::eq(self.drawing.as_ptr(), sc.d));
        let prims = self.prims.iter().filter_map(|&i| sc.d.prims.get(i)).flat_map(Prim::paint);
        ghost_prims(sc.p, sc.place, prims, f);
    }
}

/// The most nodes shown of one outline.
const MOST_NODES: usize = 512;

fn selected_nodes(m: &Model, d: &Drawing, selection: &[Id]) -> Vec<(Id, P2)> {
    let mut out = Vec::new();
    let visible: HashSet<_> = d.owners.iter().flatten().copied().collect();
    for &id in selection {
        use openarchistudio_core::model::Face;
        if !visible.contains(&id) {
            continue;
        }
        let c = match m.elements.get(id) {
            Some(Element::Component(c)) if c.adaptive.is_none() => c,
            Some(Element::Floor(_)) => {
                let contour = openarchistudio_core::contour::Contour::of(m, id);
                out.extend(contour.iter().flat_map(|c| c.nodes()).map(|p| (id, p)));
                continue;
            }
            Some(e) if m.selection_group(id).is_some() && e.sketch().is_some() => {
                if let Some(lines) = e.sketch() {
                    out.extend(lines.iter().take(128).map(|l| (id, l.start())));
                }
                continue;
            }
            Some(Element::Wall(w)) if m.selection_group(id).is_some() => {
                out.extend([(id, w.start), (id, w.end)]);
                continue;
            }
            Some(Element::DetailLine(l)) if m.selection_group(id).is_some() => {
                out.extend([(id, l.curve.start()), (id, l.curve.end())]);
                continue;
            }
            Some(Element::Door(_) | Element::Window(_)) => {
                if let Some(nodes) = d.opening_nodes(id) {
                    out.extend(nodes.iter().map(|&p| (id, p)));
                    continue;
                }
                // A reused primitive may have no nodes from the current drawing pass.
                // Use exactly the jambs and axis that dimensions and magnetic snaps use.
                for (reference, (a, b)) in m.reference_lines(id) {
                    match reference.face {
                        Face::Start | Face::End => out.extend([(id, a), (id, b)]),
                        Face::Centre => out.push((id, (a + b) * 0.5)),
                        _ => {}
                    }
                }
                continue;
            }
            // A text by the corners, the sides' middles and the centre of its box.
            Some(Element::Text(_)) => {
                out.extend(d.text_points_of(id).into_iter().flatten().map(|p| (id, d.view.mm(p))));
                continue;
            }
            Some(
                Element::Ceiling(_)
                | Element::Roof(_)
                | Element::Shaft(_)
                | Element::Shell(_)
                | Element::Morph(_)
                | Element::Toposolid(_)
                | Element::Mass(_)
                | Element::PropertyLine(_)
                | Element::Railing(_)
                | Element::FilledRegion(_),
            ) => {
                let contour = openarchistudio_core::contour::Contour::of(m, id);
                out.extend(contour.iter().flat_map(|c| c.nodes()).take(MOST_NODES).map(|p| (id, p)));
                continue;
            }
            _ => continue,
        };
        let pieces = m.component_pieces(c);
        if let Some(nodes) = snap::object_nodes(c, pieces.into_iter().flat_map(|piece| piece.outline)) {
            out.extend(nodes.map(|p| (id, p)));
        }
        out.push((id, c.at));
    }
    out
}

pub(super) fn near_node(nodes: &[(Id, P2)], v: &View, q: (f32, f32)) -> Option<(Id, P2)> {
    let point = v.mm(q);
    let distance = |p: P2| (p - point).length() * v.scale;
    nodes.iter().copied().filter(|(_, p)| distance(*p) <= 8.).min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
}

pub(super) fn paint_nodes(p: &Painter, rect: Rect, nodes: &[(Id, P2)], v: &View, q: Option<(f32, f32)>, model: Option<&Model>) {
    let hot = q.and_then(|q| near_node(nodes, v, q));
    for &(id, pt) in nodes {
        let at = pos(rect.min, v.px(pt));
        let active = hot == Some((id, pt));
        if let Some(group) = model.and_then(|m| m.selection_group(id)) {
            let hues = [[29, 122, 89], [169, 77, 160], [16, 111, 179], [187, 93, 15], [176, 53, 75], [86, 88, 189]];
            let [r, g, b] = hues[(group.as_u128() % hues.len() as u128) as usize];
            p.circle(at, if active { 5. } else { 3.75 }, canvas_pal().surface, Stroke::new(1.7, Color32::from_rgb(r, g, b)));
        } else {
            let ink = if active { canvas_pal().accent } else { canvas_pal().text };
            p.circle(at, if active { 5. } else { 3.3 }, ink, Stroke::new(1., canvas_pal().surface));
        }
        if active {
            p.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
    }
}

impl BimApp {
    pub(super) fn drag_feedback(&self, sc: &Scene, base: P2, q: (f32, f32), by: P2, f: Found, alignments: &[AlignmentResult]) {
        let tip = base + by;
        let at = sc.screen(tip);
        let ink = canvas_pal().accent;
        sc.p.extend(Shape::dashed_line(&[sc.screen(base), at], Stroke::new(1., ink), 5., 4.));
        if (tip - Self::on_guide(f, alignments)).length() < 0.01 {
            let lock = self.show_alignments(sc, alignments, Some(base));
            self.show_snap(sc, &Found { at: tip, ..f }, lock);
            if f.source.is_some_and(|id| !self.selection.contains(&id))
                && let Some(target) = self.mark_target(sc, q, &f)
            {
                self.dwell_tick(sc, q, target);
                self.show_dwell(sc, q, target);
            } else {
                self.canvas.dwell.set(None);
            }
        }
        sc.p.circle_stroke(at, 6., Stroke::new(1.5, ink));
        let text = format!("{}    {:.1}°", sc.m.field(by.length()), by.1.atan2(by.0).to_degrees());
        tag(sc.p, at + vec2(16., 20.), Align2::LEFT_TOP, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::engine::Session;

    fn check_references(m: &Model, drawing: &Drawing, ids: &[Id]) -> Vec<(Id, P2)> {
        let nodes = selected_nodes(m, drawing, ids);
        let mut uncached = Drawing::new(drawing.view);
        uncached.owners.clone_from(&drawing.owners);
        assert_eq!(nodes.len(), ids.len() * 5);
        assert_eq!(nodes, selected_nodes(m, &uncached, ids));
        nodes
    }

    #[test]
    fn plan_move_preview_uses_the_hosted_symbols_of_this_model_and_drawing_only() {
        let mut s = Session::new();
        s.script(
            r#"wall {"points": [[0, 0], [6000, 0]]}
               door {"wall": 100002, "offset": 1500}
               window {"wall": 100002, "offset": 4500}"#,
        )
        .unwrap();
        let m = Arc::clone(&s.model);
        let drawing = Arc::new(render::plan(&m, m.levels()[0].0, 800, 600));
        let owners = |ink: &MovingInk| ink.prims.iter().filter_map(|&i| drawing.owners[i]).collect::<HashSet<_>>();
        let mut ink = MovingInk::default();
        ink.prepare(&m, &drawing, &[100002]);
        assert_eq!(owners(&ink), [100002, 100003, 100004].into());
        assert!(ink.prims.windows(2).all(|pair| pair[0] < pair[1]));
        ink.prepare(&m, &drawing, &[100004]);
        assert_eq!(owners(&ink), [100004].into());
        ink.prepare(&m, &drawing, &[100002]);
        ink.prepare(&m, &Arc::new(Drawing::new(drawing.view)), &[100002]);
        assert!(ink.prims.is_empty());
        ink.prepare(&m, &drawing, &[100002]);
        // A redraw can arrive after the edit. The old ink of a removed
        // door is no longer part of the preview, even on the old plan.
        s.execute("delete", &json!({"ids":[100003]})).unwrap();
        ink.prepare(&s.model, &drawing, &[100002]);
        assert_eq!(owners(&ink), [100002, 100004].into());
    }

    #[test]
    fn selected_opening_nodes_match_dimension_references_on_oblique_slanted_and_curved_walls() {
        for wall in [
            r#"wall {"points": [[0, 0], [6000, 4000]]}"#,
            r#"wall {"points": [[0, 0], [6000, 0]], "height": 3000, "slant": -20}"#,
            r#"wall {"points": [[-3000, 0], [3000, 0]], "arc": 180, "height": 3000}"#,
        ] {
            let mut s = Session::new();
            s.script(wall).unwrap();
            s.script(
                r#"door {"wall": 100002, "offset": 2000}
                        window {"wall": 100002, "offset": 4500}"#,
            )
            .unwrap();
            let m = &s.model;
            let drawing = render::plan(m, m.levels()[0].0, 800, 600);
            let ids = [100003, 100004];
            assert!(ids.iter().all(|&id| drawing.opening_nodes(id).is_some()));
            check_references(m, &drawing, &ids);
        }
    }

    #[test]
    fn selected_opening_nodes_follow_the_current_model_after_redraw() {
        let mut s = Session::new();
        s.script(
            r#"wall {"points": [[0, 0], [6000, 0]]}
                    door {"at": [2500, 0]}
                    window {"at": [4500, 0]}"#,
        )
        .unwrap();
        let level = s.model.levels()[0].0;
        let view = render::plan_fit(&s.model, level, 800, 600, false);
        let (first, kept) = render::draw_near_kept(&s.model, level, view, false, None);
        let ids = [100003, 100004];
        let before = check_references(&s.model, &first, &ids);
        s.execute("move", &json!({"ids":[ids[0]], "by":[100,0]})).unwrap();
        let (again, _) = render::draw_near_kept(&s.model, level, view, false, Some(kept));
        let after = check_references(&s.model, &again, &ids);
        assert_ne!(before[0], after[0]);
        assert_eq!(before[5..], after[5..]);
    }
}
