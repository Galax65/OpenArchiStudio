//! The workspace as Cargo sees it: which crate a changed file is of, what stands on that crate, and the test programs there are.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const CORE: &str = "openarchistudio-core";
/// Programs of tests that drive the core from outside.
pub const CORE_TESTS: &str = "openarchistudio-core-tests";
/// The features every local build of the crates that have them has: the core's twins (crates/geometry/src/oracles.rs) and what fakes the
/// network for tests. The tests of the crates over one ask for them; for a crate's own they have to be asked for here. A crate that
/// depended on itself with one would be built first and tested after.
const LOCAL: [&str; 2] = ["oracles", "testing"];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Lib,
    Bin,
    Test,
}

/// A test program: the tests of a crate's library, of one of its binaries, or one of its `tests/`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Program {
    pub package: String,
    pub kind: Kind,
    pub name: String,
    /// Its main file from the repository, `crates/core/src/lib.rs`.
    pub source: String,
}

impl Program {
    /// What it is called here: `model-lib`, `core-tests-engine`.
    pub fn label(&self) -> String {
        format!("{}-{}", short(&self.package), if self.kind == Kind::Lib { "lib" } else { &self.name })
    }
}

#[derive(Default)]
pub struct Package {
    pub name: String,
    /// `crates/core/`, as Git writes it.
    pub folder: String,
    pub programs: Vec<Program>,
    /// Those of [`LOCAL`] it has.
    local: Vec<&'static str>,
    /// The crates of the workspace it is built with, and those only its tests are.
    on: BTreeSet<String>,
    tests_on: BTreeSet<String>,
}

pub struct Workspace {
    pub root: PathBuf,
    pub packages: BTreeMap<String, Package>,
    /// The macros that make tests, of any crate.
    makers: BTreeSet<String>,
}

/// What a change can break.
#[derive(Default, PartialEq, Debug)]
pub struct Reach {
    pub programs: BTreeSet<Program>,
    /// The packages whose own files changed.
    pub near: BTreeSet<String>,
    /// The packages to lint.
    pub lint: BTreeSet<String>,
    /// The documents the agents read are checked by a test of their own.
    pub docs: bool,
    /// What the crates ask of each other changed: the applications as they ship, without what the tests ask for, are another build.
    pub shipped: bool,
}

/// What a file of the repository stands for.
#[derive(Clone, PartialEq, Debug)]
enum What {
    /// No crate's: what reads it names it.
    Nothing,
    /// Nobody knows: everything, unless some source names it.
    Unknown,
    Docs,
    /// The crate's code, and so every crate over it.
    Code(String),
    /// Tests of the crate alone: those of its library, of one of its programs or of all of them.
    Tests(String, Option<String>),
    Everything,
}

pub fn short(package: &str) -> &str {
    package.strip_prefix("openarchistudio-").unwrap_or(package)
}

/// Folders outside the crates that no source names, and the crates built from them. The rest is found by its name ([`Workspace::named`]).
const OUTSIDE: [(&str, &str); 3] =
    [("vendor/", "openarchistudio-ui-egui"), ("translations/", "openarchistudio-i18n"), ("NOTICE", "openarchistudio-ui-egui")];

/// What no build and no test reads but by the name of a file: the rest of the repository beside the crates.
const APART: [&str; 10] =
    [".git", "LICENSE", "ci/", "crates/ui-rune/", "docs/", "examples/", "packaging/", "samples/", "scripts/", "website-main/"];

/// Tests that read every manifest: who may reach the network, and what the crates are to `cargo verify`.
const MANIFESTS: [&str; 3] = ["openarchistudio-update", "openarchistudio-geofetch", "openarchistudio-verify"];

// A Git diff records an engine update as one gitlink, even when it changes the reader or the model.
fn engine_input(path: &str) -> bool {
    matches!(path, ".gitmodules" | "upstream/BIMCraft") || path.starts_with("upstream/BIMCraft/")
}

impl Workspace {
    pub fn read(root: &Path) -> Result<Self, String> {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let args = ["metadata", "--no-deps", "--offline", "--format-version", "1"];
        let out = Command::new(cargo).args(args).current_dir(root).output().map_err(|e| format!("cargo metadata: {e}"))?;
        if !out.status.success() {
            return Err(format!("cargo metadata: {}", String::from_utf8_lossy(&out.stderr)));
        }
        let read: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
        let from = root.to_string_lossy().replace('\\', "/") + "/";
        let inside = |path: &str| path.replace('\\', "/").trim_start_matches(&from).to_owned();
        let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().to_owned();
        let list = |v: &Value, key: &str| v[key].as_array().cloned().unwrap_or_default();
        let members = list(&read, "packages");
        let names: BTreeSet<String> = members.iter().map(|p| text(p, "name")).collect();
        let packages = members.iter().map(|p| {
            let name = text(p, "name");
            let mut package = Package {
                folder: inside(&text(p, "manifest_path")).trim_end_matches("Cargo.toml").to_owned(),
                name: name.clone(),
                local: LOCAL.into_iter().filter(|f| p["features"][f].is_array()).collect(),
                ..Package::default()
            };
            // Cargo leaves out a program whose features nobody asked for.
            let default = p["features"]["default"].as_array().cloned().unwrap_or_default();
            for target in list(p, "targets").into_iter().filter(|t| list(t, "required-features").iter().all(|f| default.contains(f))) {
                let kind = match target["kind"][0].as_str() {
                    Some("lib") => Kind::Lib,
                    Some("bin") => Kind::Bin,
                    Some("test") => Kind::Test,
                    _ => continue,
                };
                let source = inside(&text(&target, "src_path"));
                // One without a test costs little, and what a macro makes tests of can't be told from the text.
                if target["test"] != false {
                    package.programs.push(Program { package: name.clone(), kind, name: text(&target, "name"), source });
                }
            }
            for dependency in list(p, "dependencies") {
                let on = text(&dependency, "name");
                if names.contains(&on) && on != name {
                    if dependency["kind"] == "dev" { &mut package.tests_on } else { &mut package.on }.insert(on);
                }
            }
            (name, package)
        });
        let packages: BTreeMap<String, Package> = packages.collect();
        let mut makers = BTreeSet::new();
        for path in rust_files(packages.values().map(|p| root.join(&p.folder)).collect()) {
            let text = std::fs::read(path).unwrap_or_default();
            if text.windows(12).any(|w| w == b"macro_rules!") {
                makers.extend(test_macros(&String::from_utf8_lossy(&text)));
            }
        }
        Ok(Self { root: root.to_owned(), packages, makers })
    }

    /// What to ask Cargo for besides these packages, so that each is the build of it all the others share.
    pub fn features<'a>(&self, packages: impl Iterator<Item = &'a str>) -> Vec<&'static str> {
        let has: BTreeSet<&str> = packages.filter_map(|p| self.packages.get(p)).flat_map(|p| p.local.iter().copied()).collect();
        has.into_iter().flat_map(|feature| ["--features", feature]).collect()
    }

    /// The core and the crates it is made of or stands on.
    pub fn core(&self) -> BTreeSet<&str> {
        self.under(CORE)
    }

    /// `package` and the crates of the workspace it is built with.
    fn under<'a>(&'a self, package: &'a str) -> BTreeSet<&'a str> {
        let mut found = BTreeSet::from([package]);
        let mut from = vec![package];
        while let Some(package) = from.pop().and_then(|name| self.packages.get(name)) {
            from.extend(package.on.iter().map(String::as_str).filter(|on| found.insert(on)));
        }
        found
    }

    pub fn programs(&self) -> impl Iterator<Item = &Program> {
        self.packages.values().flat_map(|p| &p.programs)
    }

    /// What `file` stands for by where it is.
    fn what(&self, file: &str) -> Vec<What> {
        if engine_input(file) {
            return vec![What::Code("openarchistudio-geometry".into()), What::Code("openarchistudio-formats".into())];
        }
        if file.ends_with(".md") {
            return vec![What::Docs];
        }
        let owner = self.packages.values().filter(|p| file.starts_with(&p.folder)).max_by_key(|p| p.folder.len());
        if let Some(p) = owner {
            let inside = &file[p.folder.len()..];
            if inside == "Cargo.toml" || file == "crates/build-id/build.rs" {
                let readers = MANIFESTS.map(|package| What::Tests(package.to_owned(), Some("lib".to_owned())));
                return readers.into_iter().chain([What::Code(p.name.clone())]).collect();
            }
            if let Some(test) = inside.strip_prefix("tests/") {
                let name = test.split('/').next().unwrap_or_default().trim_end_matches(".rs");
                let one = p.programs.iter().any(|q| q.kind == Kind::Test && q.name == name);
                return vec![What::Tests(p.name.clone(), one.then(|| name.to_owned()))];
            }
            if inside.starts_with("examples/") {
                return vec![What::Tests(p.name.clone(), None)];
            }
            if inside.starts_with("testdata/") {
                // The library's tests may read it as well as those of `tests/`, and other crates' do too.
                return vec![What::Tests(p.name.clone(), Some("lib".to_owned())), What::Tests(p.name.clone(), None)];
            }
            let of_tests = inside.ends_with("/tests.rs") || inside.ends_with("_tests.rs") || inside.contains("/tests/");
            if inside.starts_with("src/") && of_tests {
                return vec![What::Tests(p.name.clone(), Some("lib".to_owned()))];
            }
            return vec![What::Code(p.name.clone())];
        }
        if let Some((_, package)) = OUTSIDE.iter().find(|(prefix, _)| file.starts_with(prefix)) {
            return vec![What::Code((*package).to_owned())];
        }
        let settings = ["Cargo.", ".cargo/", "clippy.toml", "rustfmt.toml", "rust-toolchain", "ci/fast-build.toml", "ci/local-tests.toml"];
        if settings.iter().any(|s| file.starts_with(s)) {
            return vec![What::Everything];
        }
        if file.ends_with(".txt") && (file.starts_with("ci/") || file.starts_with("samples/")) {
            // Scripts the core's tests run.
            return vec![What::Tests(CORE_TESTS.to_owned(), None), What::Tests(CORE.to_owned(), Some("integration".to_owned()))];
        }
        vec![if APART.iter().any(|a| file.starts_with(a)) { What::Nothing } else { What::Unknown }]
    }

    /// The files and folders the crates' sources name in their strings (`include_bytes!("../testdata/a.jpg")`, `root.join("assets/fonts")`),
    /// each with the sources that do: what they are is what a change of the file can break. A name is taken from the folder of the source,
    /// from its crate's and from the repository's, since a source doesn't say which it means.
    fn named(&self) -> BTreeMap<String, Vec<What>> {
        let mut found: BTreeMap<String, Vec<What>> = BTreeMap::new();
        // These name the sources of others and are not built or tested with them: they say what a change of them means, tell one build from
        // another and look for messages to translate.
        let own = ["openarchistudio-verify", "openarchistudio-build-id", "openarchistudio-i18n"];
        for package in self.packages.values().filter(|p| !own.contains(&p.name.as_str())) {
            for path in rust_files(vec![self.root.join(&package.folder)]) {
                let Ok(bytes) = std::fs::read(&path) else { continue };
                let text = String::from_utf8_lossy(&bytes);
                let from = self.root.join("");
                let source = path.strip_prefix(&from).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                if source.ends_with("/agent_docs.rs") {
                    // What it reads has a run of its own (What::Docs).
                    continue;
                }
                let folder = source.rsplit_once('/').map_or("", |(folder, _)| folder);
                // Tests that stand in the source itself are at its end.
                let tests = inline_tests(&text);
                for (at, name) in strings(&text) {
                    let what = if at > tests && source[package.folder.len()..].starts_with("src/") {
                        vec![What::Tests(package.name.clone(), Some("lib".to_owned()))]
                    } else {
                        self.what(&source)
                    };
                    for base in [folder, package.folder.as_str(), ""] {
                        if let Some(named) = joined(base, name).filter(|n| !self.whole(n)) {
                            // A bare suffix may name a dotfile, but a directory like
                            // HOME/.local is no more a file name than "share".
                            if name.starts_with('.') && !name.contains('/') && self.root.join(&named).is_dir() {
                                continue;
                            }
                            let whats = found.entry(named).or_default();
                            whats.extend(what.iter().filter(|w| !whats.contains(w)).cloned().collect::<Vec<_>>());
                        }
                    }
                }
            }
        }
        found
    }

    /// Whether `folder` is a crate's or holds some: a source that names it means what is under it, and names that too.
    fn whole(&self, folder: &str) -> bool {
        let at = folder.strip_prefix("crates/").or_else(|| folder.strip_prefix("apps/")).unwrap_or(folder);
        matches!(folder, "" | "crates" | "apps") || at != folder && !at.contains('/')
    }

    /// The programs and crates the changed `files` can break: the crate's own, those of every crate built on it, and those whose
    /// tests alone use it.
    pub fn reached<'a>(&self, files: impl IntoIterator<Item = &'a str>) -> Reach {
        let mut reach = Reach::default();
        let mut code = BTreeSet::new();
        let files: Vec<&str> = files.into_iter().collect();
        let named = if files.is_empty() { BTreeMap::new() } else { self.named() };
        let reads = |file: &str| -> Vec<What> {
            let folders = file.match_indices('/').filter_map(|(at, _)| named.get(&file[..at])).flatten();
            // Nothing is built from a folder of sources but the crate they are of; a test may go over one.
            let source = self.packages.values().any(|p| file.strip_prefix(&p.folder).is_some_and(|inside| inside.starts_with("src/")));
            let folders = folders.filter(move |what| !source || matches!(what, What::Tests(..)));
            folders.chain(named.get(file).into_iter().flatten()).cloned().collect()
        };
        // A document may point at what was deleted or moved.
        reach.docs = files.iter().any(|f| !self.root.join(f).exists());
        let whats = files.iter().flat_map(|file| {
            let readers = reads(file);
            let is = self.what(file).into_iter().map(|what| match what {
                What::Unknown if readers.is_empty() => What::Everything,
                what => what,
            });
            is.collect::<Vec<_>>().into_iter().chain(readers)
        });
        reach.shipped = files.iter().any(|f| f.ends_with("Cargo.toml") || *f == "Cargo.lock" || engine_input(f));
        for what in whats {
            match what {
                What::Nothing | What::Unknown => {}
                What::Docs => reach.docs = true,
                What::Everything => code.extend(self.packages.keys().cloned()),
                What::Code(package) => {
                    code.insert(package);
                }
                What::Tests(package, one) => {
                    let named = |p: &&Program| match one.as_deref() {
                        Some("lib") => p.kind != Kind::Test,
                        Some(name) => p.kind == Kind::Test && p.name == name,
                        None => p.kind == Kind::Test,
                    };
                    let own = self.packages.get(&package).into_iter().flat_map(|p| &p.programs);
                    reach.programs.extend(own.filter(named).cloned());
                    reach.near.insert(package.clone());
                    reach.lint.insert(package);
                }
            }
        }
        reach.near.extend(code.iter().cloned());
        loop {
            let over: Vec<String> =
                self.packages.values().filter(|p| !code.contains(&p.name) && !p.on.is_disjoint(&code)).map(|p| p.name.clone()).collect();
            if over.is_empty() {
                break;
            }
            code.extend(over);
        }
        for package in self.packages.values().filter(|p| code.contains(&p.name) || !p.tests_on.is_disjoint(&code)) {
            reach.programs.extend(package.programs.iter().cloned());
            reach.lint.insert(package.name.clone());
        }
        reach
    }

    /// Whether `program` can have a test whose path holds one of `filters`, such as `schedule::a_row`: a module or a function of its
    /// sources is called as each part of one. What it has is known only once it is built, which is what this saves.
    pub fn may_have(&self, program: &Program, filters: &[String]) -> bool {
        let sources = sources(&self.root, program);
        // A test a macro makes has its name wherever the macro is used.
        let made = sources.iter().any(|text| makes_tests(text) || self.makers.iter().any(|m| text.contains(&format!("{m}!"))));
        let named = |part: &str| sources.iter().any(|text| names(text).any(|name| name.contains(part)));
        made || filters.iter().any(|f| f.split("::").filter(|part| !part.is_empty()).all(named))
    }
}

/// The names of the modules and functions in `text`.
fn names(text: &str) -> impl Iterator<Item = &str> {
    let mut words = text.split_ascii_whitespace();
    std::iter::from_fn(move || {
        words.by_ref().find(|w| matches!(*w, "fn" | "mod"))?;
        let word = words.next().unwrap_or_default();
        Some(word.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default())
    })
}

/// Whether `text` has a test whose name a macro gives it, `fn $name()`.
fn makes_tests(text: &str) -> bool {
    text.split("#[test]")
        .skip(1)
        .any(|rest| rest.split_once("fn ").is_some_and(|(between, name)| !between.contains(['{', ';']) && name.starts_with('$')))
}

/// The macros of `text` that make tests.
fn test_macros(text: &str) -> Vec<String> {
    let bodies = text.split("macro_rules!").skip(1);
    let name = |body: &str| body.split_whitespace().next().unwrap_or_default().trim_end_matches('{').to_owned();
    bodies.filter(|body| makes_tests(body)).map(name).collect()
}

/// Where the tests at the end of a source begin, `#[cfg(test)] mod tests { ... }`; its length where it has none.
fn inline_tests(text: &str) -> usize {
    let is = |(at, _): &(usize, &str)| {
        let rest = text[*at..].trim_start_matches("#[cfg(test)]").trim_start();
        rest.starts_with("mod ") && rest.lines().next().is_some_and(|l| l.trim_end().ends_with('{'))
    };
    text.match_indices("\n#[cfg(test)]").map(|(at, s)| (at + 1, s)).find(is).map_or(text.len(), |(at, _)| at)
}

/// What stands between two quotes on a line of `text` and may be a path, with where it does. What stands between two strings is taken
/// too: nothing there is the name of a file, and an escaped quote doesn't throw the count off.
fn strings(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    text.split_inclusive('\n')
        .flat_map(move |line| {
            let mut from = at;
            at += line.len();
            line.split('"').map(move |part| {
                let start = from;
                from += part.len() + 1;
                (start, part)
            })
        })
        .filter(|(_, part)| {
            let named = part.contains('/')
                || part
                    .rsplit_once('.')
                    .is_some_and(|(_, end)| (1..=8).contains(&end.len()) && end.bytes().all(|b| b.is_ascii_alphanumeric()));
            let spaced = part.split('/').any(|name| name.starts_with(' ') || name.ends_with(' '));
            named && !spaced && part.len() < 200 && !part.contains([':', '<', '>', '{', '}', '(', ')', ';', '=', '*', '\\'])
        })
}

/// `name` from the folder `base` of the repository, without its `..`; none above the repository.
fn joined(base: &str, name: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in name.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." {
            parts.pop()?;
        } else {
            parts.push(part);
        }
    }
    Some(parts.join("/"))
}

/// The Rust files in `from`, files or folders, but those a build made.
fn rust_files(mut from: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    while let Some(path) = from.pop() {
        if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        } else if path.file_name().is_none_or(|n| n != "target")
            && let Ok(folder) = std::fs::read_dir(&path)
        {
            from.extend(folder.flatten().filter(|f| f.path().extension().is_none_or(|e| e == "rs")).map(|f| f.path()));
        }
    }
    found
}

/// The Rust files a program's own tests are in. A program of one file has what `tests/shared` holds too.
fn sources(root: &Path, program: &Program) -> Vec<String> {
    let main = root.join(&program.source);
    let mut from = vec![];
    match main.parent() {
        Some(folder) if program.kind != Kind::Test => from.push(folder.to_owned()),
        Some(folder) if main.ends_with("main.rs") => {
            from.push(folder.to_owned());
            from.extend(folder.parent().map(|tests| tests.join("shared")));
        }
        _ => from.push(main),
    }
    let read = |path: PathBuf| std::fs::read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    rust_files(from).into_iter().filter_map(|path| read(path).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> Workspace {
        Workspace::read(&crate::root().unwrap()).unwrap()
    }

    fn labels(reach: &Reach) -> Vec<String> {
        reach.programs.iter().map(Program::label).collect()
    }

    #[test]
    fn a_change_is_checked_by_what_stands_on_it() {
        let w = workspace();
        let of = |file: &str| w.reached([file]);
        let has = |reach: &Reach, label: &str| labels(reach).iter().any(|l| l == label);

        let window = of("crates/ui-egui/src/lib.rs");
        assert_eq!(labels(&window), ["openarchistudio-OpenArchiStudio", "ui-egui-lib"]);
        assert!(window.near.contains("openarchistudio-ui-egui") && !window.near.contains("openarchistudio"));

        let model = of("crates/model/src/model.rs");
        let engine = of("upstream/BIMCraft");
        assert!(engine.shipped && has(&engine, "geometry-lib") && has(&engine, "formats-lib"));
        assert!(has(&engine, "archicad-lib") && has(&engine, "ui-egui-lib") && has(&engine, "cli-integration"));
        for over in ["model-lib", "drawing-lib", "core-lib", "core-tests-engine", "core-integration", "ui-egui-lib", "cli-integration"] {
            assert!(has(&model, over), "{over}");
        }
        assert!(!has(&model, "geometry-lib") && !has(&model, "formats-lib"), "what the model stands on can't break");

        let reader = of("crates/archicad/src/lib.rs");
        assert!(has(&reader, "archicad-lib") && has(&reader, "cli-integration") && has(&reader, "openarchistudio-OpenArchiStudio"));
        for apart in ["core-lib", "core-tests-engine", "ui-egui-lib"] {
            assert!(!has(&reader, apart), "the reader stands over the core, and the window gets it from the application: {apart}");
        }
        assert!(has(&of("crates/object-library/src/convert.rs"), "archicad-lib"));
    }

    #[test]
    fn a_test_alone_is_checked_alone() {
        let w = workspace();
        let of = |file: &str| labels(&w.reached([file]));
        assert_eq!(of("crates/model/src/codes/matrix_tests.rs"), ["model-lib"]);
        assert_eq!(of("crates/core-tests/tests/engine/tests/sweep.rs"), ["core-tests-engine"]);
        assert_eq!(of("crates/core-tests/tests/shared/drawn.rs").len(), 4, "every program may use what is shared");
        assert_eq!(of("crates/core/tests/integration/rename.rs"), ["core-integration"]);
        assert_eq!(w.reached(["crates/core/tests/integration/rename.rs"]).lint, BTreeSet::from([CORE.to_owned()]));
        let support = of("crates/test-support/src/lib.rs");
        assert!(support.contains(&"core-tests-views".to_owned()) && !support.contains(&"ui-egui-lib".to_owned()), "{support:?}");
    }

    #[test]
    fn files_outside_the_crates_reach_what_reads_them() {
        let w = workspace();
        let docs = w.reached(["crates/core/CLAUDE.md", "docs/status.md"]);
        assert!(docs.docs && docs.programs.is_empty() && docs.lint.is_empty());
        assert_eq!(w.reached(["crates/ui-rune/src/main.rs", ".github/workflows/ci.yml"]), Reach::default());
        assert_eq!(w.reached(["samples/a-project.pln", "website-main/index.html"]), Reach { docs: true, ..Reach::default() });
        // The settings, and what nobody is known to read.
        for file in ["Cargo.lock", "ci/local-tests.toml", "assets/a-new-one.bin", "a-new-folder/x.toml"] {
            assert_eq!(w.reached([file]).programs.len(), w.programs().count(), "{file}");
        }
        assert!(labels(&w.reached(["translations/project/vi.po"])).contains(&"geometry-lib".to_owned()));
        assert!(labels(&w.reached(["ci/object-window.txt"])).contains(&"core-tests-engine".to_owned()));
        for package in OUTSIDE.iter().map(|(_, package)| package).chain(&MANIFESTS) {
            assert!(w.packages.contains_key(*package), "{package} is a crate");
        }
        assert!(w.reached(["docs/a-page-that-is-gone.txt"]).docs, "a document may point at it");
    }

    /// The files tests and builds read, by the sources that name them.
    #[test]
    fn a_file_reaches_the_tests_that_read_it() {
        let w = workspace();
        let of = |file: &str| {
            assert!(w.root.join(file).exists(), "{file}");
            labels(&w.reached([file]))
        };
        // The two library readers also use this picture in unit tests.
        // The objects package runs the unit tests of both its library and its oas binary.
        assert_eq!(
            of("crates/formats/testdata/gradient.jpg"),
            ["archicad-lib", "core-tests-building", "formats-lib", "objects-lib", "objects-oas", "ui-egui-lib"]
        );
        assert_eq!(of("crates/update/testdata/latest-v0.4.0.json"), ["update-lib"]);
        assert_eq!(of("crates/core-tests/testdata/object_profiles.golden.json").len(), 4);
        // Built into a crate, and so into all over it.
        for (file, over) in [
            ("upstream/BIMCraft/assets/map/world.bin", "core-tests-views"),
            ("upstream/BIMCraft/assets/map/places.tsv", "formats-lib"),
            ("assets/fonts/ibm-plex-sans/IBMPlexSans-Variable.ttf", "drawing-lib"),
            ("assets/help/view-range.jpg", "ui-egui-lib"),
            ("tools/object-library/README.md", "core-lib"),
            ("translations/project/vi.po", "core-tests-engine"),
            ("translations/ui/openarchistudio-ui.pot", "core-integration"),
            ("translations/ui/openarchistudio-ui.pot", "ui-egui-lib"),
            ("crates/plugin/tests/fixtures/update.wat", "plugin-update"),
            ("crates/plugin/tests/sample-plugin/src/lib.rs", "cli-integration"),
            ("skills/openarchistudio-pyaddins/SKILL.md", "pyaddins-lib"),
            // Read by tests as they run.
            ("packaging/env.sh", "ui-egui-lib"),
            ("packaging/windows/icon.rs", "openarchistudio-OpenArchiStudio"),
            ("samples/compound-corner.txt", "core-integration"),
            ("crates/model/Cargo.toml", "update-lib"),
            ("crates/ui-egui/Cargo.toml", "geofetch-lib"),
            ("apps/openarchistudio-cli/src/main.rs", "update-lib"),
        ] {
            let found = of(file);
            assert!(found.iter().any(|l| l == over), "{file} is read by {over}: {found:?}");
        }
        assert!(!of("crates/formats/testdata/gradient.jpg").contains(&"model-lib".to_owned()));
    }

    #[test]
    fn names_of_files_are_found_in_a_source() {
        let text = "a(\"../testdata/a.jpg\"); b(concat!(env!(\"X\"), \"/../b/c.txt\"));\nlet s = \"\\\"\"; root.join(\"assets/fonts\"); \"e.g. this\"";
        let found: Vec<&str> = strings(text).map(|(_, name)| name).collect();
        assert_eq!(found, ["../testdata/a.jpg", "/../b/c.txt", "assets/fonts"]);
        assert_eq!(joined("crates/a/src", "../testdata/a.jpg").as_deref(), Some("crates/a/testdata/a.jpg"));
        assert_eq!(joined("crates", "../../up"), None);
        let source = "#[cfg(test)]\nmod far_tests;\nfn a() {}\n#[cfg(test)]\nmod tests {\n}";
        assert_eq!(&source[inline_tests(source)..], "#[cfg(test)]\nmod tests {\n}");
        assert_eq!(inline_tests("fn a() {}"), 9);
    }

    /// A source no `mod` names is not compiled, and its tests are neither run nor missed.
    #[test]
    fn every_source_is_a_module_of_its_crate() {
        let root = crate::root().unwrap();
        let folders = ["crates", "apps"].iter().flat_map(|part| std::fs::read_dir(root.join(part)).unwrap());
        let mut apart = Vec::new();
        for folder in folders.map(|f| f.unwrap().path()) {
            let files = rust_files(["src", "tests"].map(|part| folder.join(part)).into());
            let texts: BTreeMap<&Path, String> = files.iter().map(|f| (f.as_path(), std::fs::read_to_string(f).unwrap())).collect();
            let says = |file: &Path, line: &str| texts.get(file).is_some_and(|t| t.lines().any(|l| l.trim().ends_with(line)));
            for file in &files {
                let (name, within) = (file.file_name().unwrap().to_str().unwrap(), file.parent().unwrap());
                let program = within.ends_with("tests") && within.parent() == Some(&folder);
                if program || matches!(name, "main.rs" | "lib.rs") {
                    continue;
                }
                // `a/mod.rs` is the module `a`, as `a.rs` beside the folder is.
                let own = if name == "mod.rs" { within } else { &file.with_extension("") };
                let (owner, module) = (own.parent().unwrap(), format!("mod {};", own.file_name().unwrap().to_str().unwrap()));
                let above = ["lib.rs", "main.rs", "mod.rs"].map(|n| owner.join(n)).into_iter().chain([owner.with_extension("rs")]);
                // A module in a module written in the file, or one whose place is given.
                let placed = format!("{name}\"]");
                if !above.into_iter().any(|f| says(&f, &module)) && !texts.keys().any(|f| says(f, &placed)) {
                    apart.push(file.strip_prefix(&root).unwrap().to_path_buf());
                }
            }
        }
        assert!(apart.is_empty(), "no `mod` names these sources, so nothing builds them: {apart:#?}");
    }

    #[test]
    fn a_test_a_macro_makes_can_be_anywhere_the_macro_is() {
        // Not written out, or this file would have such a macro.
        let text = "RULES cases {\n($($name:ident)*) => { $(\n#[TEST]\nfn $name() {}\n)* }\n}\nRULES other { () => {} }";
        let text = text.replace("RULES", "macro_rules!").replace("TEST", "test");
        assert_eq!(test_macros(&text), ["cases"]);
        assert!(makes_tests(&text) && !makes_tests("#[test]\nfn a() {}\nmacro_rules! m { ($f:ident) => { fn $f() {} } }"));
    }

    /// Two builds that write a project differently must not take each other for the same.
    #[test]
    fn the_identity_of_a_build_covers_all_that_reads_and_writes_a_project() {
        let w = workspace();
        let text = std::fs::read_to_string(w.root.join("crates/build-id/build.rs")).unwrap();
        let list = text.split_once("SOURCE_INPUTS: &[&str] = &[").unwrap().1.split_once("];").unwrap().0;
        let inputs: Vec<&str> = list.lines().filter_map(|l| l.trim().strip_prefix('"')?.strip_suffix("\",")).collect();
        assert!(inputs.iter().all(|i| w.root.join(i).exists()), "{inputs:?}");
        let covered = |path: &str| inputs.iter().any(|i| path == *i || path.strip_prefix(i).is_some_and(|rest| rest.starts_with('/')));
        // The reader of Archicad's projects, and all it and the core are made of. The last has no code.
        let mut crates: BTreeSet<&str> = w.core();
        for package in w.under("openarchistudio-archicad") {
            crates.insert(package);
        }
        crates.remove("openarchistudio-features");
        assert!(crates.contains("openarchistudio-oas") && crates.contains("openarchistudio-objects"), "{crates:?}");
        for package in crates.iter().map(|p| &w.packages[*p]) {
            for part in ["Cargo.toml", "build.rs", "src"].map(|part| format!("{}{part}", package.folder)) {
                assert!(covered(&part) || !w.root.join(&part).exists(), "{part} is not in SOURCE_INPUTS (crates/build-id/build.rs)");
            }
        }
        for (path, whats) in w.named() {
            let built = whats.iter().any(|what| matches!(what, What::Code(p) if crates.contains(p.as_str())));
            // The part of a folder a list names: the rest of the path is put together by a macro.
            let part = inputs.iter().any(|i| i.strip_prefix(path.as_str()).is_some_and(|rest| rest.starts_with('/')));
            let read = w.root.join(&path).exists() && !covered(&path) && !part;
            assert!(!(built && read), "{path} is built into the core and not in SOURCE_INPUTS (crates/build-id/build.rs)");
        }
    }

    #[test]
    fn a_name_finds_the_programs_that_can_have_it() {
        let w = workspace();
        let having =
            |filter: &str| -> Vec<String> { w.programs().filter(|p| w.may_have(p, &[filter.to_owned()])).map(Program::label).collect() };
        assert_eq!(having("packages::tests::a_name_finds_the_programs"), ["verify-openarchistudio-verify"]);
        assert!(having("hostile_params_never_panic").contains(&"core-tests-engine".to_owned()));
        assert!(having(&["no", "such", "test"].join("_")).is_empty());
        assert_eq!(names("pub(crate) mod a;\n#[test]\nfn b_c() {}").collect::<Vec<_>>(), ["a", "b_c"]);
    }

    #[test]
    fn the_core_is_all_it_is_made_of() {
        let w = workspace();
        let core = w.core();
        for package in ["geometry", "formats", "parametric", "model", "drawing", "exchange", "core"] {
            assert!(core.contains(format!("openarchistudio-{package}").as_str()), "{package}");
        }
        assert!(!core.contains("openarchistudio-archicad") && !core.contains("openarchistudio-ui-egui"));
    }
}
