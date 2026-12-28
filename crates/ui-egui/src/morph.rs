//! The Morph tool: its Options Bar and the morph its clicks make, in a plan or on a face of the 3D view; and Modify Morph, what the
//! menu does to the morphs selected.
use crate::{
    BimApp, Status, Tool,
    archicad::mode_response,
    icons::Icon,
    lang::{t, tf},
    properties::number,
};
use egui::{TextEdit, Ui};
use openarchistudio_core::{
    geom::P2,
    model::{Element, Id, Model, Morph, TOL},
    morph_of,
    view3d::P3,
};
use openarchistudio_i18n::msg;
use serde_json::{Value, json};

/// What the tool's clicks draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Method {
    /// An outline, corner by corner.
    #[default]
    Polygon,
    /// Two corners of a rectangle square to the axes.
    Rectangle,
    /// A side of a rectangle, then how far across.
    Rotated,
    /// An outline as a polygon's, then the line it turns about.
    Revolved,
}

impl Method {
    const ALL: [(Method, Icon, &'static str); 4] = [
        (Method::Polygon, Icon::Polyline, msg!("Polygon")),
        (Method::Rectangle, Icon::Rectangle, msg!("Rectangle")),
        (Method::Rotated, Icon::RotatedRectangle, msg!("Rotated rectangle")),
        (Method::Revolved, Icon::Revolve, msg!("Revolved")),
    ];
}

/// The tool's settings, and what it has drawn besides the points of the click it waits for.
pub(crate) struct Morphing {
    pub(crate) method: Method,
    height: String,
    turn: String,
    material: Option<String>,
    /// The outline a Revolved morph turns, and whether it closes: its axis is next.
    profile: Option<(Vec<P2>, bool)>,
    /// The level it is begun on, and how high over it: on the face clicked in the 3D view, else on the level.
    on: Option<(Id, f64)>,
}

impl Morphing {
    pub(crate) fn new(units: openarchistudio_core::units::Units) -> Morphing {
        Morphing { method: Method::default(), height: units.length(1000.), turn: "360".into(), material: None, profile: None, on: None }
    }

    /// Whether the clicks are corners of an outline, which Enter or its first corner ends.
    pub(crate) fn outlining(&self) -> bool {
        matches!(self.method, Method::Polygon | Method::Revolved) && self.profile.is_none()
    }

    /// The outline drawn already, once its axis is next.
    pub(crate) fn profile(&self) -> Option<&(Vec<P2>, bool)> {
        self.profile.as_ref()
    }

    pub(crate) fn forget(&mut self) {
        (self.profile, self.on) = (None, None);
    }

    /// The outline `pts` are of, where they are enough for one.
    fn outline(&self, pts: &[P2]) -> Option<Vec<P2>> {
        match (self.method, pts) {
            (Method::Polygon, [_, _, _, ..]) => Some(pts.to_vec()),
            (Method::Rectangle, &[a, b]) => Some(vec![a, P2(b.0, a.1), b, P2(a.0, b.1)]),
            (Method::Rotated, &[a, b, c]) => {
                let side = (b - a).unit().perp();
                let by = side * (c - a).dot(side);
                Some(vec![a, b, b + by, a + by])
            }
            _ => None,
        }
    }

    /// The `morph` command that `pts` are clicked for; none while they are too few.
    fn params(&self, m: &Model, level: Id, pts: &[P2]) -> Option<Result<Value, String>> {
        let (level, offset) = self.on.unwrap_or((level, 0.));
        let points = |list: &[P2]| -> Vec<Value> { list.iter().map(|p| crate::canvas::point(*p)).collect() };
        let mut p = json!({"level": level, "offset": offset});
        if let Some(material) = self.material.as_ref().filter(|n| m.materials.contains_key(*n)) {
            p["material"] = json!(material);
        }
        if self.method == Method::Revolved {
            let (profile, closed) = self.profile.as_ref()?;
            let [_, _] = pts else { return None };
            let Some(turn) = number(&self.turn) else { return Some(Err(tf("morph: `{}` is not an angle", &[&self.turn]))) };
            p["profile"] = json!(points(profile));
            p["closed"] = json!(closed);
            p["axis"] = json!(points(pts));
            p["turn"] = json!(turn);
            return Some(Ok(p));
        }
        p["boundary"] = json!(points(&self.outline(pts)?));
        let height = if self.height.trim().is_empty() { Some(0.) } else { m.units.parse(&self.height) };
        let Some(height) = height else { return Some(Err(tf("morph: `{}` is not a height", &[&self.height]))) };
        p["height"] = json!(height);
        Some(Ok(p))
    }

    /// The morph that `pts` make on `level`, to show before it is made.
    pub(crate) fn drawn(&self, m: &Model, level: Id, pts: &[P2]) -> Option<Morph> {
        morph_of(m, &self.params(m, level, pts)?.ok()?).ok()
    }

    /// The same in space, by its edges; the lines clicked so far where they make none yet.
    pub(crate) fn wire(&self, m: &Model, pts: &[P2]) -> Vec<(P3, P3)> {
        let Some((level, offset)) = self.on else { return Vec::new() };
        let z = m.elevation(level) + offset;
        let at = |p: P2| [p.0, p.1, z];
        let run = |list: &[P2]| -> Vec<(P3, P3)> { list.windows(2).filter_map(|w| Some((at(*w.first()?), at(*w.last()?)))).collect() };
        let mut out = self.drawn(m, level, pts).map_or_else(|| run(pts), |morph| edges(&morph, m));
        if let Some((profile, closed)) = &self.profile {
            out.extend(run(profile));
            if let (true, Some(a), Some(b)) = (*closed, profile.first(), profile.last()) {
                out.push((at(*b), at(*a)));
            }
        }
        out
    }
}

/// The edges a morph shows, where they stand.
pub(crate) fn edges(s: &Morph, m: &Model) -> Vec<(P3, P3)> {
    every_edge(s, m).into_iter().filter(|(.., shown)| *shown).map(|(a, b, _)| (a, b)).collect()
}

/// Every edge of a morph, where it stands, and whether it shows: a soft or a hidden one doesn't.
pub(crate) fn every_edge(s: &Morph, m: &Model) -> Vec<(P3, P3, bool)> {
    let (frame, kinds) = (s.frame(m), s.body.kinds());
    let shown = |e: &[u32; 2]| kinds.get(e).is_none_or(|k| *k == openarchistudio_core::polyhedron::EdgeKind::Hard);
    let at = |i: u32| frame.place(s.body.point(i));
    s.body.joins().into_keys().map(|e| (at(e[0]), at(e[1]), shown(&e))).collect()
}

/// What the menu does to the selection's morphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Modify {
    Convert,
    Merge,
    Solidify,
    Cover,
    Edges(&'static str),
    Combine(&'static str),
}

impl Modify {
    pub(crate) const ALL: [(Modify, &'static str, &'static str); 10] = [
        (Modify::Convert, "ui.morph.convert", msg!("Convert Selection to Morph")),
        (Modify::Merge, "ui.morph.merge", msg!("Smooth and Merge Faces")),
        (Modify::Solidify, "ui.morph.solidify", msg!("Check and Solidify")),
        (Modify::Cover, "ui.morph.cover", msg!("Cover with Faces")),
        (Modify::Edges("hard"), "ui.morph.hard", msg!("All Edges Hard")),
        (Modify::Edges("soft"), "ui.morph.soft", msg!("All Edges Soft")),
        (Modify::Edges("hidden"), "ui.morph.hidden", msg!("All Edges Hidden")),
        (Modify::Combine("union"), "ui.morph.union", msg!("Union of Morphs")),
        (Modify::Combine("subtract"), "ui.morph.subtract", msg!("Subtract from the First Morph")),
        (Modify::Combine("intersect"), "ui.morph.intersect", msg!("Intersection of Morphs")),
    ];
}

impl BimApp {
    /// How the tool draws one, and how high, or how far round.
    pub(crate) fn morph_options(&mut self, ui: &mut Ui) {
        let was = self.morph.method;
        for (method, icon, name) in Method::ALL {
            if mode_response(ui, icon, name, was == method).clicked() {
                self.morph.method = method;
            }
        }
        // The clicks of one method mean nothing to another.
        if self.morph.method != was {
            self.morph.forget();
            self.tool = Tool::Morph(Vec::new());
        }
        let revolved = self.morph.method == Method::Revolved;
        if revolved {
            let l = ui.label(t("Angle:"));
            ui.add(TextEdit::singleline(&mut self.morph.turn).desired_width(48.).hint_text("°")).labelled_by(l.id);
        } else {
            let l = ui.label(t("Height:"));
            let hint = self.session.model.units.name();
            let height = ui.add(TextEdit::singleline(&mut self.morph.height).desired_width(64.).hint_text(hint)).labelled_by(l.id);
            height.on_hover_text(t(msg!("0 makes a flat face")));
        }
        let model = std::sync::Arc::clone(&self.session.model);
        let shown = self.morph.material.clone().filter(|n| model.materials.contains_key(n));
        let tip = msg!("Building material");
        if let Some(picked) = crate::attributes::material_or(ui, &model, 181., shown.as_deref(), Some(msg!("As the walls' core")), tip) {
            self.morph.material = picked;
        }
    }

    /// The Morph tool's click at `p`, `offset` over `level`: its outline's next corner, or the point its method waits for.
    pub(crate) fn morph_click(&mut self, level: Id, offset: f64, p: P2) {
        let Tool::Morph(pts) = &mut self.tool else { return };
        if pts.is_empty() && self.morph.profile.is_none() {
            self.morph.on = Some((level, offset));
        }
        if self.morph.outlining() {
            let first = pts.len() >= 3 && pts.first().is_some_and(|f| f.dist(p) <= TOL);
            // The last corner clicked again ends it, as a double click does.
            if first || pts.last().is_some_and(|l| l.dist(p) <= TOL) {
                self.finish_morph(level, first);
            } else {
                pts.push(p);
            }
            return;
        }
        if pts.last().is_some_and(|l| l.dist(p) <= TOL) {
            return;
        }
        pts.push(p);
        let pts = pts.clone();
        if let Some(params) = self.morph.params(&self.session.model, level, &pts) {
            self.make_morph(params);
        }
    }

    /// Enter, a double click, or the first corner clicked again (`closed`): a polygon is made, a Revolved outline goes on to its axis.
    pub(crate) fn finish_morph(&mut self, level: Id, closed: bool) {
        let Tool::Morph(pts) = &mut self.tool else { return };
        if !self.morph.outlining() {
            return;
        }
        if self.morph.method == Method::Revolved {
            if pts.len() >= 2 {
                self.morph.profile = Some((std::mem::take(pts), closed));
                self.canvas.guides_reset();
            }
            return;
        }
        let pts = pts.clone();
        if let Some(params) = self.morph.params(&self.session.model, level, &pts) {
            self.make_morph(params);
        }
    }

    /// The morph, selected once made. What can't be made says why, and is drawn anew.
    fn make_morph(&mut self, params: Result<Value, String>) {
        self.canvas.guides_reset();
        self.morph.forget();
        match params {
            Ok(params) => match self.run("morph", params) {
                Some(made) => {
                    self.selection = made["id"].as_u64().into_iter().collect();
                    self.tool = Tool::Modify;
                }
                None => self.tool = Tool::Morph(Vec::new()),
            },
            Err(e) => {
                self.status = Status { text: e, error: true };
                self.tool = Tool::Morph(Vec::new());
            }
        }
    }

    /// The morphs selected, in the order they were picked.
    fn morphs_selected(&self) -> Vec<Id> {
        self.selection.iter().copied().filter(|id| self.session.model.morph(*id).is_some()).collect()
    }

    /// Whether `modify` has something to do with the selection.
    pub(crate) fn can_modify_morph(&self, modify: Modify) -> bool {
        let morphs = self.morphs_selected().len();
        match modify {
            Modify::Convert => self.selection.iter().any(|id| self.session.model.elements.get(*id).is_some_and(convertible)),
            Modify::Combine(_) => morphs >= 2 && morphs == self.selection.len(),
            _ => morphs > 0,
        }
    }

    pub(crate) fn modify_morph(&mut self, modify: Modify) {
        let morphs = self.morphs_selected();
        let each = |more: Value| -> Vec<Value> {
            let with = |id: &Id| {
                let mut p = more.clone();
                p["id"] = json!(id);
                p
            };
            morphs.iter().map(with).collect()
        };
        match modify {
            Modify::Convert => {
                let m = &self.session.model;
                let ids: Vec<Id> = self.selection.iter().copied().filter(|id| m.elements.get(*id).is_some_and(convertible)).collect();
                if let Some(made) = self.run("morph_from", json!({"ids": ids})) {
                    self.selection = made["ids"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
                }
            }
            Modify::Merge => {
                let all = each(json!({"action": "merge"})).into_iter().chain(each(json!({"action": "smooth"}))).collect();
                self.run_all(msg!("Smooth and Merge Faces"), "edit_morph", all);
            }
            Modify::Solidify => {
                self.run_all(msg!("Check and Solidify"), "edit_morph", each(json!({"action": "solidify"})));
            }
            Modify::Cover => {
                self.run_all(msg!("Cover with Faces"), "edit_morph", each(json!({"action": "cover"})));
            }
            Modify::Edges(kind) => {
                self.run_all(msg!("Edges of a Morph"), "edit_morph", each(json!({"action": "edges", "kind": kind})));
            }
            Modify::Combine(operation) => {
                if let Some((first, with)) = morphs.split_first() {
                    let params = json!({"id": first, "action": "combine", "with": with, "operation": operation});
                    if self.run("edit_morph", params).is_some() {
                        self.selection = vec![*first];
                    }
                }
            }
        }
    }

    /// Modify Morph's rows, in the Design menu and the right-click menu; those with nothing to do are grey.
    pub(crate) fn morph_menu(&self, ui: &mut Ui) -> Option<Modify> {
        ui.set_min_width(250.);
        let mut picked = None;
        for (i, (modify, id, name)) in Modify::ALL.into_iter().enumerate() {
            if matches!(i, 1 | 4 | 7) {
                ui.separator();
            }
            let keys = self.shortcuts.hints(id, 1).join(" ");
            let row = egui::Button::new(t(name)).right_text(keys).frame_when_inactive(false);
            if ui.add_enabled(self.can_modify_morph(modify), row).clicked() {
                picked = Some(modify);
                ui.close();
            }
        }
        picked
    }
}

/// Whether element `e` has a body to make a morph of.
fn convertible(e: &Element) -> bool {
    !matches!(e, Element::Morph(_)) && openarchistudio_core::solid_operations::eligible(e)
}
