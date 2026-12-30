//! A view's story limits and the elements that cross them. The geometry belongs
//! to the scene, so opening a view does not have to build any solids to resolve it.
use super::{Guid, Id, Look, Model};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoryRange {
    pub first: Guid,
    pub last: Guid,
    #[serde(default)]
    pub cut: bool,
}

impl StoryRange {
    pub(super) fn check(self, m: &Model) -> Result<(), String> {
        let elevation = |id| m.level(id).map(|l| l.elevation).ok_or_else(|| format!("stories_3d: {id} is not a level"));
        if elevation(self.first)? > elevation(self.last)? {
            return Err("stories_3d: first level is above the last".into());
        }
        Ok(())
    }

    pub(super) fn band(self, m: &Model) -> Option<StoryBand> {
        let bottom = m.level(self.first)?.elevation;
        let last = m.level(self.last)?.elevation;
        // The last selected story goes up to the next distinct elevation.
        // There is no upper plane above the highest story.
        let top = m.lookup().levels().map(|id| m.elevation(id)).filter(|&z| z > last).min_by(f64::total_cmp);
        Some(StoryBand { bottom, top, cut: self.cut })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StoryBand {
    pub bottom: f64,
    pub top: Option<f64>,
    pub cut: bool,
}

impl StoryBand {
    /// Touching the plane from below doesn't put a solid on the story above.
    /// A flat item on a datum belongs to the story that starts there.
    pub fn intersects(self, lo: f64, hi: f64) -> bool {
        (hi > self.bottom || lo == self.bottom) && self.top.is_none_or(|z| lo < z)
    }
}

/// A scene's answer for one range. The view's layer and category masks are
/// independent, as is the manual section box, including while it is dragged.
#[derive(PartialEq)]
pub struct StoryMask {
    pub band: StoryBand,
    hidden: BTreeSet<Id>,
    frame: Option<([f64; 3], [f64; 3])>,
}

impl StoryMask {
    pub fn new(band: StoryBand) -> Self {
        Self { band, hidden: BTreeSet::new(), frame: None }
    }

    /// One already measured box per element. Datum lines don't size the view.
    pub fn include(&mut self, id: Id, [lo, hi]: [[f64; 3]; 2], datum: bool) {
        if !self.band.intersects(lo[2], hi[2]) {
            self.hidden.insert(id);
        } else if !datum {
            let (a, b) = self.frame.get_or_insert((lo, hi));
            for i in 0..3 {
                a[i] = a[i].min(lo[i]);
                b[i] = b[i].max(hi[i]);
            }
        }
    }

    pub(super) fn shows(&self, id: Id) -> bool {
        !self.hidden.contains(&id)
    }

    pub(super) fn frame(&self) -> Option<([f64; 3], [f64; 3])> {
        // Only the horizontal planes should cut material. Keep the four
        // artificial sides (and an unbounded top) outside the geometry.
        self.frame
            .map(|(lo, hi)| ([lo[0] - 1., lo[1] - 1., self.band.bottom], [hi[0] + 1., hi[1] + 1., self.band.top.unwrap_or(hi[2] + 1.)]))
    }
}

impl Look {
    pub fn story_band(&self) -> Option<StoryBand> {
        self.stories
    }

    /// Editable box, independent of the current clipping range.
    pub fn manual_section_box(&self) -> Option<([f64; 3], [f64; 3])> {
        self.section
    }

    /// Extent for paper framing without evaluating the model's solids again.
    pub fn story_frame(&self) -> Option<([f64; 3], [f64; 3])> {
        self.story_mask.as_ref()?.frame.map(|frame| self.section_box().unwrap_or(frame))
    }

    pub fn story_mask_ready(&self) -> bool {
        self.story_mask.is_some()
    }

    pub fn with_story_mask(&self, mask: &Arc<StoryMask>) -> Cow<'_, Look> {
        if self.stories != Some(mask.band) || self.story_mask.as_ref().is_some_and(|s| Arc::ptr_eq(s, mask)) {
            return Cow::Borrowed(self);
        }
        Cow::Owned(Look { story_mask: Some(Arc::clone(mask)), ..self.clone() })
    }
}
