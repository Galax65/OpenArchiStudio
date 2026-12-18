//! Where a project comes from, and what the program's arguments ask: `--sample` (the default), `--highrise`, a file (opened by the
//! core's `open`, as egui does), and `--rev` or `--openarchistudio` for the profile. A flag this crate does not know (Rune's own, `--software`)
//! is left to whoever reads it, and the last project named wins, as in the egui app.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use openarchistudio_core::engine::Session;
use openarchistudio_core::sample::SAMPLE;
use serde_json::json;

use crate::profile::Profile;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Sample,
    Highrise,
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub source: Source,
    pub profile: Profile,
}

impl Default for Start {
    fn default() -> Start {
        Start { source: Source::Sample, profile: Profile::OpenArchiStudio }
    }
}

/// What the arguments (the program's own, without its name) ask.
pub fn parse(args: &[OsString]) -> Start {
    let mut start = Start::default();
    for arg in args {
        match arg.to_str() {
            Some("--sample") => start.source = Source::Sample,
            Some("--highrise") => start.source = Source::Highrise,
            Some("--rev") => start.profile = Profile::Rev,
            Some("--openarchistudio") => start.profile = Profile::OpenArchiStudio,
            Some(flag) if flag.starts_with('-') => {}
            _ => start.source = Source::File(PathBuf::from(arg)),
        }
    }
    start
}

/// Whether the window opens the file once it is up, not the core's `open` at the start: a Revit file takes minutes to read, and an object
/// opens in a document of its own over a project left as it is (egui's `open_later`). The start is then an empty project.
pub fn opens_later(path: &Path) -> bool {
    crate::revit::is_revit(path) || openarchistudio_core::files::is_object_source(path)
}

/// A session as a window starts one: the DWG reader and writer of `openarchistudio-dwg` handed to it (`dwg.rs`).
fn fresh() -> Session {
    let mut session = Session::new();
    session.object_reader = Some(openarchistudio_objects::read_sources);
    #[cfg(feature = "archicad")]
    {
        session.picture_reader = Some(openarchistudio_objects::library_pictures);
    }
    #[cfg(feature = "archicad-live")]
    {
        session.object_sources = Some(openarchistudio_objects::discover);
    }
    crate::dwg::attach(&mut session);
    session
}

/// The session a start opens on, and what stopped it, if anything: a project that would not open leaves an empty one and says why.
/// Nothing is left to undo, as in egui's start.
pub fn load(source: &Source) -> (Session, Option<String>) {
    let mut session = fresh();
    let made = match source {
        Source::Sample => session.script(SAMPLE).map(|_| ()),
        Source::Highrise => session.execute("highrise", &json!({})).map(|_| ()),
        Source::File(path) if opens_later(path) => Ok(()),
        Source::File(path) => session.execute("open", &json!({ "path": path })).map(|_| ()),
    };
    match made {
        Ok(()) => {
            let (model, path) = ((*session.model).clone(), session.path.clone());
            session.reset(model, path);
            (session, None)
        }
        Err(why) => (fresh(), Some(why)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_arguments_name_a_project_and_a_profile() {
        assert_eq!(parse(&args(&[])), Start::default());
        assert_eq!(parse(&args(&["--highrise", "--rev"])), Start { source: Source::Highrise, profile: Profile::Rev });
        assert_eq!(parse(&args(&["house.arch"])).source, Source::File("house.arch".into()));
        assert_eq!(parse(&args(&["a.arch", "--sample"])).source, Source::Sample, "the last project wins");
        assert_eq!(parse(&args(&["--rev", "--openarchistudio"])).profile, Profile::OpenArchiStudio);
        assert_eq!(parse(&args(&["--software"])), Start::default(), "a flag this crate does not know asks nothing of it");
    }

    #[test]
    fn a_revit_file_or_an_object_is_left_for_the_window_to_open_once_it_is_up() {
        for name in ["house.rvt", "HOUSE.RVT", "chair.rfa", "chair.bimf"] {
            let path = std::path::Path::new(name);
            assert!(opens_later(path), "{name}");
            // Not the core's `open`, which would refuse it: the start is an empty project and says nothing.
            let (session, why) = load(&Source::File(path.into()));
            assert!(why.is_none() && session.path.is_none(), "{name}: {why:?}");
        }
        for name in ["house.arch", "house.bimc", "house.ifc", "object.json", "house"] {
            assert!(!opens_later(std::path::Path::new(name)), "{name}");
        }
        assert!(load(&Source::File("/no/such/project.arch".into())).1.is_some(), "a project is still the core's to open");
    }

    #[test]
    fn a_project_that_will_not_open_leaves_an_empty_one_and_says_why() {
        let (session, why) = load(&Source::File("/no/such/project.arch".into()));
        assert!(why.is_some());
        assert!(session.path.is_none(), "an empty project has no file");
        let (session, why) = load(&Source::Sample);
        assert!(why.is_none() && session.model.levels().len() >= 2, "the sample house has its levels");
    }
}
