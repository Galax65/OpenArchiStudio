//! Which build of OpenArchiStudio a program is. A crate of its own, over nothing: the identity changes with every source and commit,
//! and only a program that says it is built again, not the core.

/// A Git commit, with a fingerprint of the core's sources where they differ from it; a fingerprint alone in an archive and in tests.
pub const BUILD: &str = env!("OPENARCHISTUDIO_BUILD_ID");
