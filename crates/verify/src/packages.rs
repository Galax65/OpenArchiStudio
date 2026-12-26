//! The workspace as Cargo sees it: which crate a changed file is of, what stands on that crate, and the test programs there are.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const CORE: &str = "openarchistudio-core";
/// Programs of tests that drive the core from outside.
pub const CORE_TESTS: &str = "openarchistudio-core-tests";
/// The feature every local build of the core's crates has (crates/geometry/src/oracles.rs). The tests of the crates over one ask for it;
/// for a crate's own it has to be asked for here. A crate that depended on itself with it would be built first and tested after.
pub const TWINS: &str = "oracles";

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
    /// It has twins of what it works out by a shortcut ([`TWINS`]).
    pub twins: bool,
    /// The crates of the workspace it is built with, and those only its tests are.
    on: BTreeSet<String>,
    tests_on: BTreeSet<String>,
}

pub struct Workspace {
    pub root: PathBuf,
    pub packages: BTreeMap<String, Package>,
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
}

/// What a file of the repository stands for.
#[derive(PartialEq, Debug)]
enum What {
    Nothing,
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

/// Files outside the crates, by how they begin, and what they stand for: a crate reads them when it is built or tested.
const OUTSIDE: [(&str, &[&str]); 9] = [
    ("translations/ui/", &["openarchistudio-ui-egui", "openarchistudio-i18n"]),
    ("translations/project/", &["openarchistudio-geometry"]),
    ("assets/app-icon/", &["openarchistudio", "openarchistudio-ui-egui"]),
    ("assets/help/", &["openarchistudio-ui-egui"]),
    ("assets/", &["openarchistudio-formats"]),
    ("vendor/", &["openarchistudio-ui-egui"]),
    ("tools/object-library/", &[CORE]),
    ("skills/", &["openarchistudio-pyaddins"]),
    ("packaging/windows/icon.rs", &["openarchistudio"]),
];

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
                twins: p["features"][TWINS].is_array(),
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
                let program = Program { package: name.clone(), kind, name: text(&target, "name"), source };
                if sources(root, &program).iter().any(|text| text.contains("#[test]")) {
                    package.programs.push(program);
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
        Ok(Self { root: root.to_owned(), packages: packages.collect() })
    }

    /// The core and the crates it is made of or stands on.
    /// What to ask Cargo for besides these packages, so that each is the build of it all the others share.
    pub fn features<'a>(&self, mut packages: impl Iterator<Item = &'a str>) -> &'static [&'static str] {
        let twins = packages.any(|p| self.packages.get(p).is_some_and(|p| p.twins));
        if twins { &["--features", TWINS] } else { &[] }
    }

    pub fn core(&self) -> BTreeSet<&str> {
        let mut found = BTreeSet::from([CORE]);
        let mut from = vec![CORE];
        while let Some(package) = from.pop().and_then(|name| self.packages.get(name)) {
            from.extend(package.on.iter().map(String::as_str).filter(|on| found.insert(on)));
        }
        found
    }

    pub fn programs(&self) -> impl Iterator<Item = &Program> {
        self.packages.values().flat_map(|p| &p.programs)
    }

    fn what(&self, file: &str) -> Vec<What> {
        let owner = self.packages.values().filter(|p| file.starts_with(&p.folder)).max_by_key(|p| p.folder.len());
        if file.ends_with(".md") && !file.starts_with("skills/") {
            return vec![What::Docs];
        }
        if let Some(p) = owner {
            let inside = &file[p.folder.len()..];
            if let Some(test) = inside.strip_prefix("tests/") {
                let name = test.split('/').next().unwrap_or_default().trim_end_matches(".rs");
                let one = p.programs.iter().any(|q| q.kind == Kind::Test && q.name == name);
                return vec![What::Tests(p.name.clone(), one.then(|| name.to_owned()))];
            }
            if inside.starts_with("examples/") || inside.starts_with("testdata/") {
                return vec![What::Tests(p.name.clone(), None)];
            }
            let of_tests = inside.ends_with("/tests.rs") || inside.ends_with("_tests.rs") || inside.contains("/tests/");
            if inside.starts_with("src/") && of_tests {
                return vec![What::Tests(p.name.clone(), Some("lib".to_owned()))];
            }
            return vec![What::Code(p.name.clone())];
        }
        if let Some((_, packages)) = OUTSIDE.iter().find(|(prefix, _)| file.starts_with(prefix)) {
            return packages.iter().map(|p| What::Code((*p).to_owned())).collect();
        }
        let settings = ["Cargo.", ".cargo/", "clippy.toml", "rustfmt.toml", "rust-toolchain", "ci/fast-build.toml", "ci/local-tests.toml"];
        if settings.iter().any(|s| file.starts_with(s)) {
            return vec![What::Everything];
        }
        if file.starts_with("ci/") || file.starts_with("samples/") && file.ends_with(".txt") {
            // Scripts the core's tests run.
            return vec![What::Tests(CORE_TESTS.to_owned(), None), What::Tests(CORE.to_owned(), Some("integration".to_owned()))];
        }
        vec![What::Nothing]
    }

    /// The programs and crates the changed `files` can break: the crate's own, those of every crate built on it, and those whose
    /// tests alone use it.
    pub fn reached<'a>(&self, files: impl IntoIterator<Item = &'a str>) -> Reach {
        let mut reach = Reach::default();
        let mut code = BTreeSet::new();
        for what in files.into_iter().flat_map(|f| self.what(f)) {
            match what {
                What::Nothing => {}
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
        let named = |part: &str| sources.iter().any(|text| names(text).any(|name| name.contains(part)));
        filters.iter().any(|f| f.split("::").filter(|part| !part.is_empty()).all(named))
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
    let mut texts = Vec::new();
    while let Some(path) = from.pop() {
        if let Ok(folder) = std::fs::read_dir(&path) {
            from.extend(folder.flatten().map(|f| f.path()));
        } else if path.extension().is_some_and(|e| e == "rs") {
            texts.extend(std::fs::read(&path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
    texts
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
        assert_eq!(of("crates/model/src/codes/rule_tests.rs"), ["model-lib"]);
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
        assert_eq!(w.reached(["samples/house.arch", "crates/ui-rune/src/main.rs", ".github/workflows/ci.yml"]), Reach::default());
        assert_eq!(w.reached(["Cargo.lock"]).programs.len(), w.programs().count());
        assert!(labels(&w.reached(["translations/project/vi.po"])).contains(&"geometry-lib".to_owned()));
        assert!(labels(&w.reached(["ci/object-window.txt"])).contains(&"core-tests-engine".to_owned()));
        for (_, packages) in OUTSIDE {
            assert!(packages.iter().all(|p| w.packages.contains_key(*p)), "{packages:?} are crates");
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
