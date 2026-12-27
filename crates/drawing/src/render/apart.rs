//! A plan's passes that draw each element by itself, drawn on every core: each few elements into a drawing of their own, and those
//! put together in the elements' order, so what comes out is what drawing one after another makes, primitive for primitive.

use super::*;
use rayon::prelude::*;

/// The most runs of elements a pass is shared out in, and the most elements of one.
const RUNS: usize = 256;
const LONGEST: usize = 64;

/// Each of `items` drawn by `draw` into `d`, in their order, and what it says of each. `with` makes what the elements one core draws
/// share (their placed shapes). `draw` reads of `d` only how it draws, never what was drawn before.
pub(crate) fn each<T: Sync, S, R: Send>(
    d: &mut Drawing,
    items: &[T],
    with: impl Fn() -> S + Sync,
    draw: impl Fn(&mut Drawing, &mut S, &T) -> R + Sync,
) -> Vec<R> {
    let in_turn = |d: &mut Drawing, items: &[T]| -> Vec<R> {
        let mut shared = with();
        items.iter().map(|item| draw(d, &mut shared, item)).collect()
    };
    if items.len() < 2 {
        return in_turn(d, items);
    }
    let runs: Vec<(Drawing, &[T])> = items.chunks((items.len() / RUNS).clamp(1, LONGEST)).map(|run| (d.blank(), run)).collect();
    let drawn: Vec<(Drawing, &[T], Vec<R>)> = runs
        .into_par_iter()
        .map(|(mut part, run)| {
            let said = in_turn(&mut part, run);
            (part, run, said)
        })
        .collect();
    let mut out = Vec::with_capacity(items.len());
    for (part, run, said) in drawn {
        // The pixels its image fills may cover are counted over the whole drawing: what has any is drawn in its turn.
        if part.pictured == 0 {
            d.append(part);
            out.extend(said);
        } else {
            out.extend(in_turn(d, run));
        }
    }
    out
}

impl Drawing {
    /// A drawing of nothing that draws as this one does now.
    fn blank(&self) -> Drawing {
        let mut d = Drawing::new(self.view);
        d.rounded_print_origin = self.rounded_print_origin;
        (d.weights, d.k, d.paper, d.detail) = (self.weights, self.k, self.paper, self.detail);
        d.pattern_styles = std::sync::Arc::clone(&self.pattern_styles);
        (d.owner, d.part, d.sub, d.stage, d.drawer) = (self.owner, self.part, self.sub, self.stage, self.drawer);
        d
    }

    /// What `part`, a [`Drawing::blank`] of this one, drew, after what is drawn already.
    fn append(&mut self, mut part: Drawing) {
        self.mark();
        part.mark();
        self.subs.resize(self.prims.len(), None);
        part.subs.resize(part.prims.len(), None);
        if !part.prims.is_empty() {
            (self.owner, self.part, self.sub) = (part.owner, part.part, part.sub);
        }
        self.prims.append(&mut part.prims);
        self.owners.append(&mut part.owners);
        self.parts.append(&mut part.parts);
        self.pens.append(&mut part.pens);
        self.subs.append(&mut part.subs);
        self.stages.append(&mut part.stages);
        self.drawers.append(&mut part.drawers);
        (self.stage, self.drawer) = (part.stage, part.drawer);
        self.dimension_labels.append(&mut part.dimension_labels);
        self.on_top.append(&mut part.on_top);
        self.apertures.append(&mut part.apertures);
        self.opening_nodes.append(&mut part.opening_nodes);
        self.window_bound |= part.window_bound;
        for note in part.notes {
            if self.notes.len() < 32 && !self.notes.contains(&note) {
                self.notes.push(note);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_drawn_apart_is_the_pass_drawn_in_turn() {
        let view = View { scale: 1.0, cx: 0.0, cy: 0.0, width: 100, height: 100, angle: 0.0 };
        let items: Vec<u64> = (0..1000).collect();
        let draw = |d: &mut Drawing, _: &mut (), id: &u64| {
            d.drawing(Some(*id));
            if id.is_multiple_of(3) {
                return None;
            }
            d.owner = Some(*id);
            for k in 0..id % 4 {
                d.line(&[P2(0.0, k as f64), P2(*id as f64, 0.0)], Pen::PROJECTION, INK, false);
            }
            // The same few notes from many elements, more than a drawing says.
            d.notes.push(format!("note {}", id % 40));
            Some(*id)
        };
        let begin = || {
            let mut d = Drawing::new(view);
            d.stage(stage::FLOOR);
            d.owner = Some(7);
            d.line(&[P2(0.0, 0.0), P2(1.0, 0.0)], Pen::PROJECTION, INK, false);
            d
        };
        let mut apart = begin();
        let said = each(&mut apart, &items, || (), draw);
        let mut turn = begin();
        let expected: Vec<_> = items.iter().map(|id| draw(&mut turn, &mut (), id)).collect();
        turn.mark();
        assert_eq!(said, expected);
        assert_eq!((&apart.owners, &apart.stages, &apart.drawers), (&turn.owners, &turn.stages, &turn.drawers));
        assert_eq!(again::first_difference(&apart, &turn), None);
        assert_eq!(apart.notes.len(), 32);
        assert_eq!(
            apart.notes,
            turn.notes.iter().fold(Vec::new(), |mut kept, n| {
                if kept.len() < 32 && !kept.contains(n) {
                    kept.push(n.clone());
                }
                kept
            })
        );
    }
}
