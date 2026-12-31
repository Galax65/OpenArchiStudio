//! The Magic Wand, as Archicad's: a shape of the Draw panel that takes the outline of what a plan shows ([`wand`]) and makes with
//! it what the tool in hand makes: walls, detail lines, or the lines of a floor, a roof, a filled region or any other sketch.

use std::sync::{Arc, Weak};

use openarchistudio_core::curves::{self, Curve};
use openarchistudio_core::draw::Shape;
use openarchistudio_core::geom::P2;
use openarchistudio_core::model::Model;
use openarchistudio_core::render::Drawing;
use openarchistudio_core::sketch::SketchLine;
use openarchistudio_core::wand::{self, Traced};
use openarchistudio_i18n::msg;

use crate::draw::Target;
use crate::lang::t;
use crate::{BimApp, Status};

#[derive(Default)]
pub(crate) struct Wand {
    /// Visibility and the set of owners can change without a model edit.
    edges: Option<(Weak<Model>, Weak<Drawing>, wand::Wand)>,
}

impl BimApp {
    /// Whether the view is one the wand works in: a plan, with no sketch on another plane.
    pub(crate) fn wand_offered(&self) -> bool {
        self.plan_key().is_some()
            && self.sketch.as_ref().is_none_or(|sk| sk.surface.is_none())
            && !self.editing_straight_profile()
            && !self.editing_curtain_profile()
    }

    pub(crate) fn wand_in_hand(&self) -> bool {
        self.shape() == Shape::Wand
    }

    /// The outline a click at `at` takes, of the elements `shown`, by an edge within `reach`.
    pub(crate) fn wand_at(&mut self, at: P2, reach: f64, shown: &Arc<Drawing>) -> Option<Traced> {
        let model = &self.session.model;
        let known = matches!(&self.ac.wand.edges, Some((m, d, _)) if m.ptr_eq(&Arc::downgrade(model)) && d.ptr_eq(&Arc::downgrade(shown)));
        if !known {
            let owners = shown.owners.iter().flatten().copied().collect();
            self.ac.wand.edges = Some((Arc::downgrade(model), Arc::downgrade(shown), wand::Wand::new(model, &owners)));
        }
        self.ac.wand.edges.as_ref().and_then(|(.., edges)| edges.at(at, reach))
    }

    /// Makes what the tool in hand makes along the outline at `at`.
    pub(crate) fn wand_click(&mut self, at: P2, reach: f64, shown: &Arc<Drawing>) {
        let Some(found) = self.wand_at(at, reach, shown) else {
            self.status = Status { text: t(msg!("Nothing here has an outline or closes an area round this point.")).into(), error: true };
            return;
        };
        match self.target() {
            Some(Target::Wall) => {
                if let Some(level) = self.plan_level() {
                    self.make_walls(level, &found.outline);
                }
            }
            Some(Target::Detail) => {
                if let Some(view) = self.plan_key() {
                    // One line all along, where the lines are of kinds that join.
                    let joined = curves::join(&found.outline).map_or(found.outline, |c| vec![c]);
                    self.make_detail_lines(view, &joined);
                }
            }
            Some(Target::Sketch) => self.wand_sketch(found),
            None => {}
        }
    }

    /// The outline in the sketch, which is finished where one outline is all it takes, as a contour drawn closed does.
    fn wand_sketch(&mut self, found: Traced) {
        let Some(sk) = &mut self.sketch else { return };
        let single = found.closed && !self.ac.multiple_loops && sk.simple_outline() && sk.lines.is_empty();
        let curves: Vec<Curve> = found.outline.into_iter().chain(found.holes.into_iter().flatten()).collect();
        if !sk.put_outline(curves.into_iter().map(SketchLine::from).collect()) {
            let text = t(msg!("This outline is already in the sketch: the same outline is not drawn twice."));
            self.status = Status { text: text.into(), error: false };
            return;
        }
        self.status = Status::default();
        if single {
            self.finish_sketch();
        } else if !found.closed {
            self.status = Status { text: t(msg!("The outline taken is open: draw the lines that close it.")).into(), error: false };
        }
    }
}
