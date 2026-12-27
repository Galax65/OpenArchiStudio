//! What `link::manage` has for the crates below `openarchistudio-exchange`, which holds the rest of it.

impl crate::model::PlacedImage {
    /// Copies of the same linked page can carry different cached revisions.
    /// Keep each copy intact until the user asks to reload the source.
    pub fn same_image_source(&self, other: &Self) -> bool {
        self.external_only == other.external_only
            && self.manual_update == other.manual_update
            && self.page == other.page
            && self.path == other.path
            && (self.path.is_some() || self.picture == other.picture)
    }
}
