//! What `groups::commands` has for the crates below `openarchistudio-core`, which holds the rest of it.

use crate::ids::Guid;
use crate::model::Model;
use std::sync::Arc;

/// The group in Edit Group: its instance, the project and the undo steps when the edit began (for Cancel), what joins it at
/// Finish (`added`), what leaves it (`removed`, elements that stay) and the members deleted meanwhile (`deleted`, by member).
#[derive(Clone, Debug)]
pub struct GroupEdit {
    pub group: Guid,
    pub before: Arc<Model>,
    pub undo_len: usize,
    pub added: Vec<Guid>,
    pub removed: Vec<Guid>,
    /// Members whose elements were deleted in the edit, by member GUID: they leave the type at Finish.
    pub deleted: Vec<Guid>,
}
