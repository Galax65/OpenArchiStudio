//! An object's views (F4), as Revit's object editor has them: the Ref. Level floor and ceiling plans and the four elevations,
//! Front, Back, Left and Right. Each is the project's own drawing of a scratch model the object is placed in (`stage`): its
//! level is Ref. Level, each of the object's reference planes is a project reference plane there (named as it is, mapped back
//! to the object's plane by GUID; neither the project nor the object is touched), and the four elevations look at it from
//! outside, Front looking north (+y, the object's back), as Revit's do. The plan cuts the forms at its cut plane
//! ([`plan_cut`]); a project's plans never cut a component.

use super::ObjectDefinition;
use super::Val;
use crate::geom;
use crate::geom::P2;
use crate::hosting::ReferencePlane;
use crate::ids::Guid;
use crate::ids::Id;
use crate::model::Element;
use crate::model::Model;
use crate::model::Section;
use crate::render;
use crate::render::Drawing;
use crate::render::View;
use crate::view3d;
use crate::view3d::P3;
pub use openarchistudio_model::object::views::*;
use std::collections::BTreeMap;
use std::collections::HashMap;

/// The views that show a plane of `normal` flat (Go To View's list, before {3D}, which shows any): the two plans for a
/// level plane, Front and Back or Left and Right for an upright one square to them; none for another.
pub fn flat_views(normal: P3) -> Vec<Which> {
    Which::ALL.into_iter().filter(|w| w.faces(normal)).collect()
}

/// A scratch model an object is placed in, made ready for its views.
pub struct Staged {
    pub model: Model,
    /// Ref. Level.
    pub level: Id,
    elevations: Vec<(Side, Id, P2)>,
    /// Each reference plane of the scratch model, the object's plane it stands for, by GUID.
    pub planes: BTreeMap<Id, Guid>,
    /// What the views frame, in the object's axes: what it takes up, 300 mm beyond, and at least 1.5 m from its origin each
    /// way but down, as the modelling view frames it.
    pub room: (P3, P3),
    /// The object's reference lines, each from its start to its end: drawn over every view.
    lines: Vec<(P3, P3)>,
    /// The heights the floor plan sees, mm, lowest and highest: what its View Range sets. None, every form whatever
    /// its height, as an object's plan sees until its View Range is set.
    pub seen: Option<(f64, f64)>,
}

/// How far the elevations stand outside what they look at.
const OUTSIDE: f64 = 1000.0;

/// Which of `object`'s forms (by place) view `which` (none, {3D}) at `detail` leaves out by their Visibility Settings (F8),
/// sized by `values`: a plan by Plan/RCP (only when cut, where its cut plane at `cut` mm passes through it), an elevation by
/// Front/Back or Left/Right as it looks along the object's y or x, {3D} by the detail level alone. What an object's views draw
/// halftone, so a hidden form can still be seen and picked, as Revit's object views do.
pub fn hidden_in(
    object: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    which: Option<Which>,
    detail: crate::graphics::Detail,
    cut: f64,
) -> Vec<bool> {
    use super::visibility::{Visibility, class};
    let shapes = object.shapes(values);
    object
        .forms
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let Some(v): Option<Visibility> = f.visibility else { return false };
            let shown = match which {
                None => v.in_3d(detail),
                Some(Which::Plan | Which::Ceiling) => {
                    let through = shapes.iter().any(|s| s.index == i && s.min[2] < cut && cut < s.max[2]);
                    v.in_plan(detail, through)
                }
                Some(Which::Elevation(side)) => v.along(class(side.looking(), P2(1.0, 0.0)), detail, false),
            };
            !shown
        })
        .collect()
}

/// Whether view `which` (none, {3D}) at `detail` draws piece `p` by its Visibility Settings (F8): a plan by Plan/RCP, cut
/// where its cut plane at `cut` mm passes through the piece; an elevation by Front/Back or Left/Right; {3D} by the detail
/// level alone. One with none, always.
fn draws_piece(p: &super::Piece, which: Option<Which>, detail: crate::graphics::Detail, cut: f64) -> bool {
    use super::visibility::class;
    match (p.vis, which) {
        (None, _) => true,
        (Some(v), None) => v.in_3d(detail),
        (Some(v), Some(Which::Plan | Which::Ceiling)) => v.in_plan(detail, p.bottom < cut && cut < p.top),
        (Some(v), Some(Which::Elevation(side))) => v.along(class(side.looking(), P2(1.0, 0.0)), detail, false),
    }
}

/// Nested instance `i`'s solids, in the object's axes, as view `which` of `st` draws them: the pieces its Visibility
/// Settings leave in the view, at the Detail Level it is drawn at, a plan's cut plane counted. What the view picks and boxes
/// it by: nothing, where it draws none of it.
fn nested_drawn(object: &ObjectDefinition, values: &BTreeMap<String, Val>, st: &Staged, which: Which, i: usize) -> Vec<[P3; 3]> {
    let detail = st.view_id(which).and_then(|id| crate::graphics::graphics_of(&st.model, id)).map(|g| g.detail).unwrap_or_default();
    object.instance_pieces(i, values).into_iter().filter(|p| draws_piece(p, Some(which), detail, st.cut())).flat_map(|p| p.tris).collect()
}

/// What `object` takes up sized by `values`, in its axes, its least and greatest corners: what any of its types draws (a form
/// the type hides is still drawn, halftone); an object that builds nothing, two metres round its origin.
pub fn extents(object: &ObjectDefinition, values: &BTreeMap<String, Val>) -> (P3, P3) {
    // An annotation object is a sheet of paper: its frame is Width by Height, not the size of what happens to be drawn on it.
    // A symbol past that edge is clipped until Width or Height says otherwise, as a sheet's is.
    // A title block's is its type's paper, Sheet Width by Sheet Height.
    if object.is_paper() {
        let size = |name: &str, default: f64| match values.get(name) {
            Some(Val::Number(x)) if x.is_finite() && *x > 1.0 => *x,
            _ => default,
        };
        let (width, height) = if object.is_title_block() {
            (size(crate::object::title_block::SHEET_WIDTH, 420.0), size(crate::object::title_block::SHEET_HEIGHT, 297.0))
        } else {
            (size("Width", 200.0), size("Height", 150.0))
        };
        return ([0.0, 0.0, 0.0], [width, height, 0.0]);
    }
    let mut every = object.clone();
    every.forms.iter_mut().for_each(|f| f.visible = None);
    let shapes = every.shapes(values);
    let lo: P3 = std::array::from_fn(|i| shapes.iter().map(|s| s.min[i]).fold(f64::INFINITY, f64::min));
    let hi: P3 = std::array::from_fn(|i| shapes.iter().map(|s| s.max[i]).fold(f64::NEG_INFINITY, f64::max));
    if lo.iter().chain(&hi).all(|v| v.is_finite()) { (lo, hi) } else { ([-1000.0; 3], [1000.0; 3]) }
}

/// Model `m`, the object placed in it (at the origin, unturned: a component, or a door or a window in its wall), staged for
/// its views: the first level renamed Ref. Level and the others taken away; each of `object`'s planes `shown` a reference
/// plane of the model, across `room`; the four elevations. What `object` takes up is worked out for `values`.
pub fn stage(mut m: Model, object: &ObjectDefinition, values: &BTreeMap<String, Val>, shown: &dyn Fn(Guid) -> bool) -> Staged {
    let levels: Vec<Id> = m.levels().iter().map(|(id, _)| *id).collect();
    let level = levels.first().copied().unwrap_or_else(|| m.insert(Element::Level(crate::model::Level::new("Ref. Level", 0.0))));
    // A door's or a window's wall stands as tall as it did, unconnected: the level its top was tied to goes.
    let gone: Vec<Guid> = levels.iter().skip(1).map(|id| m.guid(*id)).collect();
    let tied: Vec<(Id, f64)> = m
        .elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::Wall(w) if w.top_level.is_some_and(|t| gone.contains(&t)) => Some((*id, m.own_top(w) - m.own_base(w))),
            _ => None,
        })
        .collect();
    for (id, height) in tied {
        if let Some(Element::Wall(w)) = m.elements.get_mut(id) {
            (w.top_level, w.top_offset, w.height) = (None, 0.0, height);
        }
    }
    for id in levels.iter().skip(1) {
        m.elements.remove(*id);
    }
    if let Some(Element::Level(l)) = m.elements.get_mut(level) {
        l.name = "Ref. Level".into();
    }
    let (mut lo, mut hi) = extents(object, values);
    // The reference lines are in the room too, so the planes' traces and the level run past them.
    for p in object.lines.iter().flat_map(|l| [l.start, l.end]) {
        for i in 0..3 {
            (lo[i], hi[i]) = (lo[i].min(p[i]), hi[i].max(p[i]));
        }
    }
    let room: (P3, P3) = if object.is_paper() {
        // Its paper, 20 mm around it: a click across the canvas makes a line of paper millimetres, not metres.
        ([lo[0] - 20.0, lo[1] - 20.0, lo[2] - 20.0], [hi[0] + 20.0, hi[1] + 20.0, hi[2] + 20.0])
    } else {
        (
            std::array::from_fn(|i| if i == 2 { (lo[i] - 300.0).min(0.0) } else { (lo[i] - 300.0).min(-1500.0) }),
            std::array::from_fn(|i| (hi[i] + 300.0).max(1500.0)),
        )
    };
    // Ref. Level runs across the room in every elevation, as the planes' traces do, and under the reference lines drawn
    // over the views, which aren't elements of the model and so wouldn't stretch it.
    if let Some(Element::Level(l)) = m.elements.get_mut(level) {
        l.extent = Some([P2(room.0[0], room.0[1]), P2(room.1[0], room.1[1])]);
    }
    let mut planes = BTreeMap::new();
    for p in object.planes.iter().filter(|p| !p.level && shown(p.guid)) {
        let f = p.frame();
        // The line it is drawn as, across the room: the room's corners taken onto its x.
        let along = |q: P3| view3d::dot(view3d::sub(q, f.origin), f.x);
        let corners = (0..8).map(|k| [[room.0, room.1][k & 1][0], [room.0, room.1][(k >> 1) & 1][1], [room.0, room.1][k >> 2][2]]);
        let (t0, t1) = corners.map(along).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), t| (a.min(t), b.max(t)));
        let at = |t: f64| view3d::add(f.origin, view3d::mul(f.x, t));
        let plane = ReferencePlane { name: p.name.clone(), start: at(t0), end: at(t1), up: f.y };
        planes.insert(m.insert(Element::RefPlane(plane)), p.guid);
    }
    let mut elevations = Vec::new();
    // A drawing on paper (an annotation object, a title block) has no sides to look at: no elevations, and no marks of them
    // to frame its plan round.
    for side in Side::ALL.into_iter().filter(|_| !object.is_paper()) {
        let (l, r) = (side.looking(), side.right());
        let corners = [P2(room.0[0], room.0[1]), P2(room.1[0], room.0[1]), P2(room.1[0], room.1[1]), P2(room.0[0], room.1[1])];
        let back = corners.iter().map(|c| c.dot(l)).fold(f64::INFINITY, f64::min) - OUTSIDE;
        let (a, b) = corners.iter().map(|c| c.dot(r)).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), t| (a.min(t), b.max(t)));
        let start = l * back + r * a;
        let end = l * back + r * b;
        let section = Section {
            name: side.name().into(),
            type_name: None,
            number: None,
            start,
            end,
            near: None,
            depth: None,
            crop: None,
            crop_visible: true,
            reference: None,
            mark: None,
            graphics: crate::graphics::Graphics::default(),
            underlay: None,
            scope_box: None,
        };
        elevations.push((side, m.insert(Element::Elevation(section)), start));
    }
    let lines = object.lines.iter().map(|l| (l.start, l.end)).collect();
    Staged { model: m, level, elevations, planes, room, lines, seen: None }
}

/// What one of an object's views draws, for a front end that paints it as vectors: its frame, its drawing (what picks), and
/// an elevation's hidden-line picture, which the drawing goes over.
pub struct Lines {
    pub view: View,
    pub drawing: Drawing,
    pub picture: Option<crate::view3d::Image>,
}

/// What one of an object's views shows: its frame, its drawing (what picks) and its pixels.
pub struct Shown {
    pub view: View,
    pub drawing: Drawing,
    pub rgba: Vec<u8>,
}

impl Staged {
    /// The elevation looking from `side`.
    pub fn elevation(&self, side: Side) -> Option<Id> {
        self.elevations.iter().find(|(s, ..)| *s == side).map(|(_, id, _)| *id)
    }

    /// The height its plans cut at: Ref. Level's cut plane.
    pub fn cut(&self) -> f64 {
        self.model.level(self.level).map_or(crate::model::CUT_HEIGHT, |l| l.view_range.cut)
    }

    /// The view element `which` is drawn from: the level, or an elevation.
    pub fn view_id(&self, which: Which) -> Option<Id> {
        match which {
            Which::Plan | Which::Ceiling => Some(self.level),
            Which::Elevation(side) => self.elevation(side),
        }
    }

    /// Where point `p` (the object's axes) is in view `which`: in plan its x and y; in an elevation how far along its picture
    /// from the picture's line's start, and its height.
    pub fn to_view(&self, which: Which, p: P3) -> P2 {
        match which {
            Which::Plan | Which::Ceiling => P2(p[0], p[1]),
            Which::Elevation(side) => {
                let start = self.elevations.iter().find(|(s, ..)| *s == side).map_or(P2(0.0, 0.0), |(.., st)| *st);
                P2((P2(p[0], p[1]) - start).dot(side.right()), p[2])
            }
        }
    }

    /// The point of the object a point `q` of view `which` stands for: on Ref. Level in plan, on the plane through the
    /// object's origin the elevation looks at in an elevation.
    pub fn from_view(&self, which: Which, q: P2) -> P3 {
        match which {
            Which::Plan | Which::Ceiling => [q.0, q.1, 0.0],
            Which::Elevation(side) => {
                let start = self.elevations.iter().find(|(s, ..)| *s == side).map_or(P2(0.0, 0.0), |(.., st)| *st);
                let r = side.right();
                let x = r * (start + r * q.0).dot(r);
                [x.0, x.1, q.1]
            }
        }
    }

    /// The direction in the object a move `dq` in view `which` stands for.
    pub fn vector(&self, which: Which, dq: P2) -> P3 {
        match which {
            Which::Plan | Which::Ceiling => [dq.0, dq.1, 0.0],
            Which::Elevation(side) => {
                let r = side.right();
                [r.0 * dq.0, r.1 * dq.0, dq.1]
            }
        }
    }

    /// The frame that shows the whole room in a `width` by `height` picture, `zoom` times as close, moved `pan` (mm of the
    /// view) from its middle.
    pub fn frame(&self, which: Which, width: u32, height: u32, zoom: f64, pan: P2) -> View {
        let corners: Vec<P2> = (0..8)
            .map(|k| {
                [[self.room.0, self.room.1][k & 1][0], [self.room.0, self.room.1][(k >> 1) & 1][1], [self.room.0, self.room.1][k >> 2][2]]
            })
            .map(|p| self.to_view(which, p))
            .collect();
        let lo = corners.iter().fold(P2(f64::INFINITY, f64::INFINITY), |a, c| P2(a.0.min(c.0), a.1.min(c.1)));
        let hi = corners.iter().fold(P2(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, c| P2(a.0.max(c.0), a.1.max(c.1)));
        let (w, h) = (f64::from(width.max(16)), f64::from(height.max(16)));
        let fit = |lo: P2, hi: P2| 0.75 * (w / (hi.0 - lo.0).max(1.0)).min(h / (hi.1 - lo.1).max(1.0));
        // An elevation frames what it shows as the project's do (`render::section_extent`): its levels' lines run past the
        // room, with their names past their ends, which would be cut at the picture's edge.
        let (mut lo, mut hi) = (lo, hi);
        if let Which::Elevation(side) = which
            && let Some(id) = self.elevation(side)
        {
            let work = render::SectionWork::new(&self.model);
            if let Some([a, b]) = render::section_extent(&self.model, &work, id, fit(lo, hi), 1.0) {
                (lo, hi) = (P2(lo.0.min(a.0), lo.1.min(a.1)), P2(hi.0.max(b.0), hi.1.max(b.1)));
            }
        }
        let scale = fit(lo, hi) * zoom.clamp(0.05, 50.0);
        View {
            angle: 0.0,
            scale,
            cx: (lo.0 + hi.0) / 2.0 + pan.0,
            cy: (lo.1 + hi.1) / 2.0 + pan.1,
            width: width.max(16),
            height: height.max(16),
        }
    }

    /// View `which`, `width` by `height` pixels, `zoom` times as close as fitted, moved `pan` mm. Its scale is the one at
    /// which, fitted, its annotation and pens are their size on paper, so the names read as a sheet's would, and grow
    /// and shrink as it is zoomed, as a project's views' do.
    pub fn draw_lines(&mut self, which: Which, width: u32, height: u32, zoom: f64, pan: P2) -> Result<Lines, String> {
        let fitted = self.fitted(which, width, height);
        self.draw_lines_at(which, fitted, zoom, pan)
    }

    /// View `which` fitted in a `width` by `height` picture: the frame zoom and pan start from, which a front end may keep while
    /// only they change.
    ///
    /// The room fitted; then, in a plan or the ceiling plan, every elevation mark the picture leaves out or cuts at its edge
    /// (its name reaches past the room, beyond a narrow view's side) brought wholly in, as a default plan shows all
    /// four: the frame shrunk about what the marks and the room take, in a few passes, as lettering keeps its size on
    /// paper while the frame shrinks. A view that shows them all keeps the room's frame. An elevation makes room for its levels'
    /// names by itself (`frame`), and its planes run from edge to edge of the picture, their names along its top, whatever the
    /// frame.
    pub fn fitted(&mut self, which: Which, width: u32, height: u32) -> View {
        const MARGIN: f32 = 8.0;
        // Shrunk no further than this much of the room's frame, whatever a pass asks.
        const LEAST: f64 = 0.05;
        let room = self.frame(which, width, height, 1.0, P2(0.0, 0.0));
        if matches!(which, Which::Elevation(_)) {
            return room;
        }
        let (w, h) = (room.width as f32, room.height as f32);
        // A pane too small to hold a mark (or the room's frame of no scale) keeps the room's frame.
        if w <= 4.0 * MARGIN || h <= 4.0 * MARGIN || !(room.scale.is_finite() && room.scale > 0.0) {
            return room;
        }
        let (lo, hi) = ((MARGIN, MARGIN), (w - MARGIN, h - MARGIN));
        // Each elevation mark's box (its ring, arrow and name) in a frame: worked out, never drawn.
        let marks: Vec<&crate::model::Section> = self
            .elevations
            .iter()
            .filter_map(|(_, id, _)| match self.model.elements.get(*id) {
                Some(Element::Elevation(v)) => Some(v),
                _ => None,
            })
            .collect();
        let boxes = |v: &View| -> Vec<(f32, f32)> {
            marks
                .iter()
                .flat_map(|m| {
                    let r = render::elevation_mark_box(v, &self.model, m, 1.0);
                    [(r[0], r[1]), (r[2], r[3])]
                })
                .collect()
        };
        let cut = |pts: &[(f32, f32)]| {
            pts.iter().any(|p| !(p.0.is_finite() && p.1.is_finite()) || p.0 < lo.0 || p.1 < lo.1 || p.0 > hi.0 || p.1 > hi.1)
        };
        // Every mark, all four; a frame that holds them all whole stays as it is.
        if !cut(&boxes(&room)) {
            return room;
        }
        let corners = [self.room.0, self.room.1];
        let room_at = |v: &View| -> Vec<(f32, f32)> {
            (0..8).map(|k| v.px(self.to_view(which, [corners[k & 1][0], corners[(k >> 1) & 1][1], corners[k >> 2][2]]))).collect()
        };
        let mut v = room;
        for _ in 0..12 {
            let pts: Vec<(f32, f32)> = boxes(&v).into_iter().chain(room_at(&v)).collect();
            if !cut(&pts) {
                break;
            }
            let (a, z) = pts.iter().fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(a, z), p| {
                ((a.0.min(p.0), a.1.min(p.1)), (z.0.max(p.0), z.1.max(p.1)))
            });
            let s = (f64::from(hi.0 - lo.0) / f64::from(z.0 - a.0).max(1.0))
                .min(f64::from(hi.1 - lo.1) / f64::from(z.1 - a.1).max(1.0))
                .min(1.0);
            let mid = v.mm(((a.0 + z.0) / 2.0, (a.1 + z.1) / 2.0));
            let scale = (v.scale * s).max(room.scale * LEAST);
            if !(scale.is_finite() && mid.0.is_finite() && mid.1.is_finite()) {
                break;
            }
            (v.scale, v.cx, v.cy) = (scale, mid.0, mid.1);
        }
        v
    }

    /// View `which` drawn as [`draw_lines`](Self::draw_lines) draws it, from frame `fitted` ([`fitted`](Self::fitted)), `zoom`
    /// times as close, moved `pan` mm.
    pub fn draw_lines_at(&mut self, which: Which, fitted: View, zoom: f64, pan: P2) -> Result<Lines, String> {
        // A drawing on paper letters its planes' names one size on screen at any zoom, as Revit's does; a model object's, at
        // the frame's scale, as a plan at its scale.
        let paper = self.elevations.is_empty();
        let shown = if paper { fitted.scale * zoom.clamp(0.05, 50.0) } else { fitted.scale };
        let n = (crate::sheet::DENSITY / shown).clamp(1e-3, 1e5);
        if let Some(g) = self.view_id(which).and_then(|id| self.model.elements.get_mut(id)).and_then(crate::graphics::graphics_mut) {
            g.scale = Some(n);
        }
        let m = &self.model;
        let view = View { scale: fitted.scale * zoom.clamp(0.05, 50.0), cx: fitted.cx + pan.0, cy: fitted.cy + pan.1, ..fitted };
        // The reference lines, as the view sees them: seen from above in plan (and from below in the ceiling plan), across
        // an elevation where their plane is square to it, foreshortened where it isn't.
        let lines: Vec<(P2, P2)> = self.lines.iter().map(|(a, b)| (self.to_view(which, *a), self.to_view(which, *b))).collect();
        let (mut drawing, picture) = match which {
            Which::Plan => (render::object_plan(m, self.level, view, self.seen), None),
            Which::Ceiling => (render::draw_ceiling(m, self.level, view), None),
            Which::Elevation(side) => {
                let id = self.elevation(side).ok_or("the object has no such elevation")?;
                let picture = render::section_picture(m, id, view, &[]).ok_or("the elevation can't be drawn")?;
                (render::section_over(m, id, view, &picture), Some(picture))
            }
        };
        render::reference_lines(&mut drawing, &lines);
        Ok(Lines { view, drawing, picture })
    }

    /// View `which` as [`draw_lines`](Self::draw_lines) draws it, rasterized: its drawing over its picture, on paper.
    pub fn draw(&mut self, which: Which, width: u32, height: u32, zoom: f64, pan: P2) -> Result<Shown, String> {
        let Lines { view, drawing, picture } = self.draw_lines(which, width, height, zoom, pan)?;
        let rgba = render::rgba(&drawing, picture.as_ref())?;
        Ok(Shown { view, drawing, rgba })
    }

    /// The object's reference line drawn nearest point `q` of view `which` (mm), within `reach` mm of it: its place in the
    /// object's `lines`. A line seen end on is a point there, and is picked as one.
    pub fn line_at(&self, which: Which, q: P2, reach: f64) -> Option<usize> {
        self.lines_at(which, q, reach).first().copied()
    }

    /// Every reference line drawn within `reach` mm of `q` in `which`, nearest first, by its place in the object.
    pub fn lines_at(&self, which: Which, q: P2, reach: f64) -> Vec<usize> {
        let mut near: Vec<(usize, f64)> = self
            .lines
            .iter()
            .enumerate()
            .map(|(i, (a, b))| (i, geom::dist_to_segment(q, self.to_view(which, *a), self.to_view(which, *b))))
            .filter(|(_, d)| d.is_finite() && *d <= reach)
            .collect();
        near.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        near.into_iter().map(|(i, _)| i).collect()
    }

    /// The object's plane a reference plane of the scratch model drawn by `owner` stands for: Ref. Level for the level an
    /// elevation draws it as, so it is picked as the planes are (a dimension to the sill, Align, a work plane).
    pub fn plane_of(&self, owner: Id) -> Option<Guid> {
        if owner == self.level {
            return Some(super::REF_LEVEL);
        }
        self.planes.get(&owner).copied()
    }
}

/// The ends and `up` of a reference plane drawn by two clicks `a` and `b` in view `which`: in plan upright (`up` the
/// vertical); in an elevation `up` the way it looks, so its normal lies in the elevation's plane. None for two clicks at
/// one place.
pub fn new_plane(st: &Staged, which: Which, a: P2, b: P2) -> Option<(P3, P3, P3)> {
    if a.dist(b) < 1.0 {
        return None;
    }
    let up = match which {
        Which::Plan | Which::Ceiling => [0.0, 0.0, 1.0],
        Which::Elevation(side) => {
            let l = side.looking();
            [l.0, l.1, 0.0]
        }
    };
    Some((st.from_view(which, a), st.from_view(which, b), up))
}

/// Why [`new_line`] draws nothing: the view sees the work plane edge on, so a click there is no point of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeOn;

/// A reference line drawn by clicks `a` and `b` in view `which` (FE-11): its ends where the view looks through them onto the
/// work plane `on` (its frame); none for clicks closer than a millimetre; [`EdgeOn`] where the view sees the work plane edge on.
pub fn new_line(st: &Staged, which: Which, on: &super::Frame, a: P2, b: P2) -> Result<Option<(P3, P3)>, EdgeOn> {
    let looking = match which {
        Which::Plan => [0.0, 0.0, -1.0],
        Which::Ceiling => [0.0, 0.0, 1.0],
        Which::Elevation(side) => {
            let l = side.looking();
            [l.0, l.1, 0.0]
        }
    };
    let across: f64 = (0..3).map(|k| looking[k] * on.z[k]).sum();
    if across.abs() < 1e-6 {
        return Err(EdgeOn);
    }
    if a.dist(b) < 1.0 {
        return Ok(None);
    }
    let onto = |q: P2| -> P3 {
        let p = st.from_view(which, q);
        let t: f64 = (0..3).map(|k| (on.origin[k] - p[k]) * on.z[k]).sum::<f64>() / across;
        std::array::from_fn(|k| p[k] + looking[k] * t)
    };
    Ok(Some((onto(a), onto(b))))
}

/// The solid form of `object` drawn at point `at` of view `which` (sized by `values`), its place in `forms`: the one nearest
/// the eye there, in plan the highest. None where none is.
pub fn form_at(object: &ObjectDefinition, values: &BTreeMap<String, Val>, st: &Staged, which: Which, at: P2) -> Option<usize> {
    form_at_among(object, values, st, which, at, &|_| true)
}

/// [`form_at`] among the forms `shown` keeps, by place: those the view draws, so one it leaves out (hidden for now, or by
/// its Visibility Settings while the object is previewed as placed) is never what a click there takes, and one under it is.
pub fn form_at_among(
    object: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    st: &Staged,
    which: Which,
    at: P2,
    shown: &dyn Fn(usize) -> bool,
) -> Option<usize> {
    let mut read = HashMap::new();
    let mut best: Option<(f64, usize)> = None;
    for i in 0..object.forms.len() {
        if object.forms[i].void || !shown(i) {
            continue;
        }
        let Some(piece) = object.solid(i, values, &mut read).ok().flatten() else { continue };
        for t in &piece.tris {
            let q = t.map(|p| st.to_view(which, p));
            if !inside(&q, at) {
                continue;
            }
            let near = match which {
                Which::Plan => t.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max),
                Which::Ceiling => -t.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min),
                Which::Elevation(side) => -t.iter().map(|p| P2(p[0], p[1]).dot(side.looking())).fold(f64::INFINITY, f64::min),
            };
            if best.is_none_or(|(b, _)| near > b) {
                best = Some((near, i));
            }
        }
    }
    best.map(|(_, i)| i)
}

/// The nested instance of `object` drawn at point `at` of view `which` (sized by `values`), its place in `nested_instances`:
/// the one nearest the eye there, as [`form_at`] finds a form, by the pieces the view draws of it (its Visibility Settings
/// there). None where none is.
pub fn nested_at(object: &ObjectDefinition, values: &BTreeMap<String, Val>, st: &Staged, which: Which, at: P2) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for i in 0..object.nested_instances.len() {
        for t in &nested_drawn(object, values, st, which, i) {
            let q = t.map(|p| st.to_view(which, p));
            if !inside(&q, at) {
                continue;
            }
            let near = match which {
                Which::Plan => t.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max),
                Which::Ceiling => -t.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min),
                Which::Elevation(side) => -t.iter().map(|p| P2(p[0], p[1]).dot(side.looking())).fold(f64::INFINITY, f64::min),
            };
            if best.is_none_or(|(b, _)| near > b) {
                best = Some((near, i));
            }
        }
    }
    best.map(|(_, i)| i)
}

/// How near point `at` of view `which` the edges solid `tris` is seen with there pass ([`outline_edges`]), when within
/// `reach`: none past it, or where it has no edge.
fn edge_near(tris: &[[P3; 3]], st: &Staged, which: Which, at: P2, reach: f64) -> Option<f64> {
    // Off the box round what it covers, no edge of it is near: the occlusion is worked out only for the solids under the cursor.
    let seen: Vec<P2> = tris.iter().flatten().map(|p| st.to_view(which, *p)).collect();
    let lo = seen.iter().fold(P2(f64::INFINITY, f64::INFINITY), |a, q| P2(a.0.min(q.0), a.1.min(q.1)));
    let hi = seen.iter().fold(P2(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, q| P2(a.0.max(q.0), a.1.max(q.1)));
    if !(at.0 >= lo.0 - reach && at.0 <= hi.0 + reach && at.1 >= lo.1 - reach && at.1 <= hi.1 + reach) {
        return None;
    }
    seen_edges(tris, st, which)
        .iter()
        .map(|(a, b)| crate::geom::dist_to_segment(at, *a, *b))
        .filter(|d| d.is_finite() && *d <= reach)
        .min_by(f64::total_cmp)
}

/// The solid form of `object` an edge of which, as view `which` draws it (sized by `values`), passes within `reach` of
/// point `at`, its place in `forms`: the one whose edge is nearest. What a click takes while Select Elements by Face
/// is off: a form by an edge the view draws it with ([`outline_edges`]: an L's inner corner, never the hull's chord across
/// it), never by its face, which [`form_at`] takes it by. A void, never seen, is not.
pub fn form_edge_at(
    object: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    st: &Staged,
    which: Which,
    at: P2,
    reach: f64,
) -> Option<usize> {
    form_edge_at_among(object, values, st, which, at, reach, &|_| true)
}

/// [`form_edge_at`] among the forms `shown` keeps, by place, as [`form_at_among`] finds a face.
pub fn form_edge_at_among(
    object: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    st: &Staged,
    which: Which,
    at: P2,
    reach: f64,
    shown: &dyn Fn(usize) -> bool,
) -> Option<usize> {
    let mut read = HashMap::new();
    let mut best: Option<(f64, usize)> = None;
    for i in (0..object.forms.len()).filter(|i| !object.forms[*i].void && shown(*i)) {
        let Some(piece) = object.solid(i, values, &mut read).ok().flatten() else { continue };
        if let Some(d) = edge_near(&piece.tris, st, which, at, reach)
            && best.is_none_or(|(b, _)| d < b)
        {
            best = Some((d, i));
        }
    }
    best.map(|(_, i)| i)
}

/// The nested instance of `object` an edge of which, as view `which` draws it, passes within `reach` of point `at`, as
/// [`form_edge_at`] finds a form ([`nested_outline_edges`]).
pub fn nested_edge_at(
    object: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    st: &Staged,
    which: Which,
    at: P2,
    reach: f64,
) -> Option<usize> {
    (0..object.nested_instances.len())
        .filter_map(|i| edge_near(&nested_drawn(object, values, st, which, i), st, which, at, reach).map(|d| (d, i)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i)| i)
}

/// Whether selection box `boxed`, in view `which`'s millimetres, takes `part` of `object` (sized by `values`) by its faces,
/// as a box does while Select Elements by Face is on: a crossing where a face of it lies in the box, round it or
/// across it, so one drawn wholly inside a face takes what the face is of; a window where every face lies in it. A void, never
/// seen, and what builds nothing are never taken, nor a nested instance's pieces its Visibility Settings leave out of the view.
pub fn face_in_box(
    object: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    st: &Staged,
    which: Which,
    part: Part,
    boxed: &crate::geom::SelectBox,
) -> bool {
    let tris: Vec<[P3; 3]> = match part {
        Part::Form(i) if object.forms.get(i).is_some_and(|f| !f.void) => {
            object.solid(i, values, &mut HashMap::new()).ok().flatten().map(|p| p.tris).unwrap_or_default()
        }
        Part::Form(_) => Vec::new(),
        Part::Nested(i) => nested_drawn(object, values, st, which, i),
    };
    let seen = |t: &[P3; 3]| t.map(|p| st.to_view(which, p));
    if tris.is_empty() {
        false
    } else if boxed.crossing {
        tris.iter().any(|t| boxed.touches(&seen(t)))
    } else {
        tris.iter().all(|t| seen(t).iter().all(|q| q.is_finite() && boxed.holds(*q)))
    }
}

/// The edges nested instance `i` of `object` is seen with in view `which`, as [`outline_edges`] finds a form's: the pieces
/// the view draws of it, seen together, so one hides another. What it is picked, boxed and drawn selected by. Empty where the
/// view draws none of it.
pub fn nested_outline_edges(
    object: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    st: &Staged,
    which: Which,
    i: usize,
) -> Vec<(P2, P2)> {
    seen_edges(&nested_drawn(object, values, st, which, i), st, which)
}

/// The corners of form `i`'s solid (sized by `values`), in the object's axes: what a view boxes it by in a frame of its own,
/// as {3D}'s work plane's. None when there is no such form, or it doesn't build.
pub fn form_corners(object: &ObjectDefinition, values: &BTreeMap<String, Val>, i: usize) -> Vec<P3> {
    if i >= object.forms.len() {
        return Vec::new();
    }
    let mut read = HashMap::new();
    match object.solid(i, values, &mut read) {
        Ok(Some(piece)) => piece.tris.iter().flatten().copied().collect(),
        _ => Vec::new(),
    }
}

/// The solid form of `object` (sized by `values`) shown at pixel `px` of a picture taken through `cam`, the object at the
/// origin as {3D} shows it: the one nearest the eye there.
pub fn form_at_3d(object: &ObjectDefinition, values: &BTreeMap<String, Val>, cam: &view3d::Camera, px: (f64, f64)) -> Option<usize> {
    let mut read = HashMap::new();
    let mut best: Option<(f64, usize)> = None;
    for i in 0..object.forms.len() {
        if object.forms[i].void {
            continue;
        }
        let Some(piece) = object.solid(i, values, &mut read).ok().flatten() else { continue };
        for t in &piece.tris {
            let q = t.map(|p| cam.project(p));
            if q.iter().any(|(x, y, z)| !(x.is_finite() && y.is_finite() && z.is_finite())) {
                continue;
            }
            if !inside(&q.map(|(x, y, _)| P2(x, y)), P2(px.0, px.1)) {
                continue;
            }
            let near = q.iter().map(|(_, _, z)| *z).fold(f64::NEG_INFINITY, f64::max);
            if best.is_none_or(|(b, _)| near > b) {
                best = Some((near, i));
            }
        }
    }
    best.map(|(_, i)| i)
}

/// What of an object its {3D} shows at a pixel, by its place: a form (solid or void) or a nested instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Form(usize),
    Nested(usize),
}

/// The solid form or the nested instance of `object` (sized by `values`) seen at pixel `px` of a picture taken through
/// `cam`, the object at the origin as {3D} shows it: the one whose surface there is nearest the eye. A void, never seen, is
/// not; nor is a form or an instance its `visible` leaves out.
pub fn part_at_3d(object: &ObjectDefinition, values: &BTreeMap<String, Val>, cam: &view3d::Camera, px: (f64, f64)) -> Option<Part> {
    let flexed = object.flexed(values).ok()?;
    let mut read = HashMap::new();
    let mut best: Option<(f64, Part)> = None;
    let mut seen = |tris: &[[P3; 3]], part: Part| {
        for t in tris {
            if let Some(z) = depth_at(t.map(|p| cam.project(p)), px)
                && best.is_none_or(|(b, _)| z > b)
            {
                best = Some((z, part));
            }
        }
    };
    for i in 0..flexed.forms.len() {
        if flexed.forms[i].void {
            continue;
        }
        if let Some(piece) = flexed.solid(i, values, &mut read).ok().flatten() {
            seen(&piece.tris, Part::Form(i));
        }
    }
    for i in 0..object.nested_instances.len() {
        for piece in object.instance_pieces(i, values) {
            seen(&piece.tris, Part::Nested(i));
        }
    }
    best.map(|(_, part)| part)
}

/// A reference {3D} picked: which, its two ends in the object's axes, and the point of it nearest the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picked3d {
    pub reference: Reference3d,
    pub ends: (P3, P3),
    pub at: P3,
}

/// What {3D} picks references among, for an object sized by `values`: each reference and its two ends, and the
/// solids that hide what is behind them (the forms the view shows, and the nested instances). Made once for a draft; the
/// camera picks among it ([`References3d::within`]).
#[derive(Clone, Debug, Default)]
pub struct References3d {
    candidates: Vec<(Reference3d, (P3, P3))>,
    solids: Vec<[P3; 3]>,
}

impl References3d {
    /// What `object` offers {3D}'s picks: a plane or a reference line `shown` says yes to by its GUID, the
    /// edges of a form `form_shown` says yes to by its place. A void hides nothing and offers no edge.
    pub fn new(
        object: &ObjectDefinition,
        values: &BTreeMap<String, Val>,
        shown: &dyn Fn(Guid) -> bool,
        form_shown: &dyn Fn(usize) -> bool,
    ) -> References3d {
        let Ok(flexed) = object.flexed(values) else { return References3d::default() };
        let mut read = HashMap::new();
        let mut out = References3d::default();
        for i in 0..flexed.forms.len() {
            if flexed.forms[i].void || !form_shown(i) {
                continue;
            }
            if let Some(piece) = flexed.solid(i, values, &mut read).ok().flatten() {
                out.candidates.extend(super::sketch::creases(&piece.tris).into_iter().map(|e| (Reference3d::Edge(i), e)));
                out.solids.extend(piece.tris);
            }
        }
        for i in 0..object.nested_instances.len() {
            out.solids.extend(object.instance_pieces(i, values).into_iter().flat_map(|p| p.tris));
        }
        out.candidates.extend(
            super::planes::with_the_datums(&flexed.planes)
                .into_iter()
                .filter(|p| shown(p.guid))
                .map(|p| (Reference3d::Plane(p.guid), (p.start, p.end))),
        );
        out.candidates.extend(flexed.lines.iter().filter(|l| shown(l.guid)).map(|l| (Reference3d::Line(l.guid), (l.start, l.end))));
        out
    }

    /// The references seen within `reach` pixels of pixel `px` of a picture taken through `cam`, nearest first: what of each
    /// is in front of the eye, and only where no solid stands in front of it there.
    pub fn within(&self, cam: &view3d::Camera, px: (f64, f64), reach: f64) -> Vec<Picked3d> {
        let surface = |at: (f64, f64)| self.solids.iter().filter_map(|t| depth_at(t.map(|p| cam.project(p)), at)).reduce(f64::max);
        let at = P2(px.0, px.1);
        let mut found: Vec<(f64, Picked3d)> = Vec::new();
        for (r, (a, b)) in &self.candidates {
            // What of it is in front of the eye, on screen.
            let Some([ca, cb]) = cam.in_front(*a, *b) else { continue };
            let [Some(pa), Some(pb)] = [ca, cb].map(|p| {
                let (x, y, z) = cam.project(p);
                (x.is_finite() && y.is_finite() && z.is_finite()).then_some((P2(x, y), z))
            }) else {
                continue;
            };
            // The point of it on screen nearest the pixel, and how near the eye it is there.
            let d = pb.0 - pa.0;
            let len2 = d.dot(d);
            let k = if len2 > 1e-12 { ((at - pa.0).dot(d) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let on = pa.0 + d * k;
            let dist = on.dist(at);
            if dist > reach {
                continue;
            }
            let z = pa.1 + (pb.1 - pa.1) * k;
            if surface((on.0, on.1)).is_some_and(|s| s > z + 1.0 + z.abs() * 1e-6) {
                continue;
            }
            let point: P3 = std::array::from_fn(|i| ca[i] + (cb[i] - ca[i]) * k);
            found.push((dist, Picked3d { reference: *r, ends: (*a, *b), at: point }));
        }
        found.sort_by(|x, y| x.0.total_cmp(&y.0));
        found.into_iter().map(|(_, p)| p).collect()
    }
}

/// The reference of `object` (sized by `values`) seen nearest pixel `px` of a picture taken through `cam`, within `reach`
/// pixels: what Mirror - Pick Axis, Offset and Align pick in {3D}. One a solid stands in front of there doesn't
/// show, so it isn't picked; nor is what the view hides: a plane or a reference line `shown` says no to by its
/// GUID, a form `form_shown` says no to by its place.
pub fn reference_at_3d(
    object: &ObjectDefinition,
    values: &BTreeMap<String, Val>,
    cam: &view3d::Camera,
    px: (f64, f64),
    reach: f64,
    shown: &dyn Fn(Guid) -> bool,
    form_shown: &dyn Fn(usize) -> bool,
) -> Option<Picked3d> {
    References3d::new(object, values, shown, form_shown).within(cam, px, reach).into_iter().next()
}

/// The outline form `i` of `object` is seen with in view `which`: the hull of its solid's corners there. Empty for a form
/// that builds nothing.
pub fn outline(object: &ObjectDefinition, values: &BTreeMap<String, Val>, st: &Staged, which: Which, i: usize) -> Vec<P2> {
    if i >= object.forms.len() {
        return Vec::new();
    }
    let Some(piece) = object.solid(i, values, &mut HashMap::new()).ok().flatten() else { return Vec::new() };
    crate::geom::hull(piece.tris.iter().flatten().map(|p| st.to_view(which, *p)).collect())
}

/// The edges form `i` of `object` is seen with in view `which`, as segments in the view's millimetres: each edge of its solid
/// between a face turned toward the eye and one that isn't (or none), and each crease (more than [`CREASE`] degrees) between two
/// faces turned toward it, as far as no face of the solid lies in front of it: an outline with its notches and holes, a Blend's
/// top seen from above, and its real silhouette in an elevation, rather than the hull [`outline`] is. What a selected form is
/// drawn with, and what a click and a box take it by while a face doesn't select ([`form_edge_at`]). Empty for a form that
/// builds nothing.
pub fn outline_edges(object: &ObjectDefinition, values: &BTreeMap<String, Val>, st: &Staged, which: Which, i: usize) -> Vec<(P2, P2)> {
    if i >= object.forms.len() {
        return Vec::new();
    }
    let Some(piece) = object.solid(i, values, &mut HashMap::new()).ok().flatten() else { return Vec::new() };
    seen_edges(&piece.tris, st, which)
}

/// The edges solid `tris` (in the object's axes) is seen with in view `which`, as [`outline_edges`] says.
fn seen_edges(solid: &[[P3; 3]], st: &Staged, which: Which) -> Vec<(P2, P2)> {
    let eye: P3 = match which {
        Which::Plan => [0.0, 0.0, 1.0],
        Which::Ceiling => [0.0, 0.0, -1.0],
        Which::Elevation(side) => {
            let l = side.looking();
            [-l.0, -l.1, 0.0]
        }
    };
    let key = |p: &P3| p.map(|x| (x * 1e4).round() as i64);
    // Each edge, either way round, and the unit normals of the triangles along it.
    type Ends = ([i64; 3], [i64; 3]);
    let mut edges: BTreeMap<Ends, (P3, P3, Vec<P3>)> = BTreeMap::new();
    let mut tris: Vec<[P3; 3]> = Vec::new();
    for t in solid {
        let n = view3d::cross(view3d::sub(t[1], t[0]), view3d::sub(t[2], t[0]));
        let len = view3d::dot(n, n).sqrt();
        if len.is_nan() || len <= 1e-12 {
            continue;
        }
        let n = view3d::mul(n, 1.0 / len);
        tris.push(*t);
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (ka, kb) = (key(&a), key(&b));
            let k2 = if ka <= kb { (ka, kb) } else { (kb, ka) };
            edges.entry(k2).or_insert_with(|| (a, b, Vec::new())).2.push(n);
        }
    }
    let crease = CREASE.to_radians().cos();
    let facing = |n: &P3| view3d::dot(*n, eye) > 1e-6;
    // Past this many triangles, edges are drawn without asking what hides them: the work grows with edges times triangles.
    let occlude = tris.len() <= MAX_OCCLUDERS;
    let mut out: Vec<(P2, P2)> = Vec::new();
    for (a, b, normals) in edges.into_values() {
        let toward: Vec<&P3> = normals.iter().filter(|n| facing(n)).collect();
        let seen = match (toward.len(), normals.len()) {
            (0, _) => false,
            (t, n) if t < n || n == 1 => true,
            // Every face along it turned to the eye: a crease where two of them turn apart.
            _ => toward.iter().any(|x| toward.iter().any(|y| view3d::dot(**x, **y) < crease)),
        };
        if !seen {
            continue;
        }
        // In pieces, each kept where nothing of the solid lies between its middle and the eye.
        const PIECES: usize = 8;
        let at = |s: f64| view3d::add(a, view3d::mul(view3d::sub(b, a), s));
        let mut run: Option<f64> = None;
        for k in 0..=PIECES {
            let shown = k < PIECES && (!occlude || !hidden(&tris, at((k as f64 + 0.5) / PIECES as f64), eye));
            match (shown, run) {
                (true, None) => run = Some(k as f64 / PIECES as f64),
                (false, Some(from)) => {
                    let (p, q) = (st.to_view(which, at(from)), st.to_view(which, at(k as f64 / PIECES as f64)));
                    if p.dist(q) > 1e-6 {
                        out.push((p, q));
                    }
                    run = None;
                }
                _ => {}
            }
        }
    }
    out
}

/// How far apart, degrees, two faces both turned to the eye turn at an edge for it to be drawn: the sketch's crease.
const CREASE: f64 = 20.0;

/// The most triangles a selected form's edges are hidden behind.
const MAX_OCCLUDERS: usize = 4000;

/// Whether a triangle of `tris` lies between point `p` and the eye far off along `eye`: met strictly inside, past `p`.
fn hidden(tris: &[[P3; 3]], p: P3, eye: P3) -> bool {
    const EPS: f64 = 1e-7;
    tris.iter().any(|t| {
        let (e1, e2) = (view3d::sub(t[1], t[0]), view3d::sub(t[2], t[0]));
        let h = view3d::cross(eye, e2);
        let det = view3d::dot(e1, h);
        if det.abs() < 1e-12 {
            return false;
        }
        let s = view3d::sub(p, t[0]);
        let u = view3d::dot(s, h) / det;
        let q = view3d::cross(s, e1);
        let v = view3d::dot(eye, q) / det;
        let dist = view3d::dot(e2, q) / det;
        u > EPS && v > EPS && u + v < 1.0 - EPS && dist > 1e-3
    })
}

/// Whether `p` is inside triangle `t` (either way round), its edges counting.
fn inside(t: &[P2; 3], p: P2) -> bool {
    let side = |a: P2, b: P2| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
    let area = (t[1].0 - t[0].0) * (t[2].1 - t[0].1) - (t[1].1 - t[0].1) * (t[2].0 - t[0].0);
    area.abs() > 1e-9 && (s.iter().all(|x| *x >= -1e-9) || s.iter().all(|x| *x <= 1e-9))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Go To View's list: the views that show a plane flat, either side of it; none for an askew one.
    #[test]
    fn the_views_that_show_a_plane_flat_are_the_plans_for_a_level_one_and_two_elevations_for_an_upright_one() {
        assert_eq!(flat_views([0.0, 0.0, -1.0]), [Which::Plan, Which::Ceiling]);
        assert_eq!(flat_views([0.0, -1.0, 0.0]), [Which::Elevation(Side::Back), Which::Elevation(Side::Front)]);
        assert_eq!(flat_views([1.0, 0.0, 0.0]), [Which::Elevation(Side::Left), Which::Elevation(Side::Right)]);
        assert!(flat_views([1.0, 1.0, 0.0]).is_empty(), "askew to every elevation");
        assert!(Which::Plan.faces([0.0, 0.0, 2.0]) && !Which::Plan.faces([0.0, 1.0, 0.0]));
        assert!(!Which::Plan.faces([0.0, 0.0, 0.0]));
    }
}
