//! Resolve the story range against the scene we actually draw, including
//! component parameters for the view, edits laid over the base and scans.
use super::{Look, Scan, Scene, bounds};
use crate::graphics::StoryMask;
use std::borrow::Cow;
use std::sync::Arc;

fn include_scans(mask: &mut StoryMask, scans: &[Scan]) {
    for scan in scans {
        if let Some(b) = bounds(scan.corners.into_iter()) {
            mask.include(scan.owner, b, false);
        }
    }
}

/// A stream can ask which nodes to load before it has a scene. Respect the
/// whole scan's extent first, then clip nodes only if cutting was requested.
pub(super) fn for_scans<'a>(look: &'a Look, scans: &[Scan]) -> Cow<'a, Look> {
    let Some(band) = look.story_band().filter(|_| !look.story_mask_ready()) else { return Cow::Borrowed(look) };
    let mut mask = StoryMask::new(band);
    include_scans(&mut mask, scans);
    look.with_story_mask(&Arc::new(mask))
}

impl Scene {
    /// Bind an unfiltered or previously bound look to this scene. Cached on the
    /// scene, not the view: two edits can put one owner on different stories.
    pub fn look_in_stories<'a>(&self, look: &'a Look) -> Cow<'a, Look> {
        let Some(band) = look.story_band() else { return Cow::Borrowed(look) };
        let mut slot = self.story_mask.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mask) = slot.as_ref().filter(|m| m.band == band) {
            return look.with_story_mask(mask);
        }
        let mut mask = StoryMask::new(band);
        for (_, span) in self.runs() {
            if !span.at.is_empty() {
                mask.include(span.id, span.bounds, false);
            }
        }
        include_scans(&mut mask, self.every_scan());
        let base = self.under.as_ref().map_or(self, |u| &u.scene);
        for (id, _, corners) in &base.levels {
            if let Some(b) = bounds(corners.iter().copied()) {
                mask.include(*id, b, true);
            }
        }
        for (id, edges) in &base.boxes {
            if let Some(b) = bounds(edges.iter().flatten().copied()) {
                mask.include(*id, b, true);
            }
        }
        look.with_story_mask(slot.insert(Arc::new(mask)))
    }
}
