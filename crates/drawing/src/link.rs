//! What `link` has for the crates below `openarchistudio-exchange`, which holds the rest of it.

use crate::ids::Id;
pub use openarchistudio_model::link::*;

/// The owner of the fills that union what a link builds in a plan: no element has it, a pick never answers it, and the
/// drawing puts it under the project's with the rest of the link.
pub(crate) const UNION: Id = Id::MAX;

#[cfg(test)]
mod tests {
    use crate::ids::LINKED;

    #[test]
    fn a_line_keeps_its_pen_when_a_link_goes_under_the_projects() {
        use crate::pen::Pen;
        use crate::render::{Drawing, Rgb, View};
        let mut d = Drawing::new(View { angle: 0.0, scale: 1.0, cx: 0.0, cy: 0.0, width: 10, height: 10 });
        d.own(Some(7));
        d.stroke(vec![(0.0, 0.0), (1.0, 1.0)], Pen::CUT, Rgb(0, 0, 0), None, false);
        d.own(Some(LINKED));
        d.stroke(vec![(2.0, 2.0), (3.0, 3.0)], Pen::PROJECTION, Rgb(0, 0, 0), None, false);
        d.linked_under();
        assert_eq!(d.owners, [Some(LINKED), Some(7)]);
        assert_eq!(d.pens, [Some(Pen::PROJECTION), Some(Pen::CUT)], "each line's pen goes with it");
    }
}
