//! `cargo verify`: the checks of a change, as fast as this machine does them while its user works on it.
//!
//! ```text
//! cargo verify                    what the files changed since the last commit can break
//! cargo verify near               the changed crates alone: their own tests, formatting and Clippy
//! cargo verify all                everything a commit needs
//! cargo verify model schedule::   one or more crates, or parts of the workspace: fmt objects core integration window lint; other
//!                                 words choose tests by name, and with a minus before them leave tests out
//! cargo verify schedule::a_row    the tests of that name wherever they are; only the programs that can have one are built
//! cargo verify plan ...           what any of these would run
//! cargo verify build [desktop|cli]    local binaries sharing the test cache (both by default)
//! cargo verify within 5000 PROGRAM ARGUMENTS...    any program, stopped when it and what it starts hold more than 5000 MB
//! ```
//!
//! Builds run one after another and each one's tests beside the next build. Every build has the settings of `ci/fast-build.toml`
//! and `ci/local-tests.toml` and keeps the compiler's incremental state, so a second run builds only what the change reaches.
mod guard;
mod load;
mod packages;
mod shards;
mod turn;

use guard::{Place, Room};
use load::Load;
use packages::{CORE_TESTS, Kind, Program, Reach, Workspace, short};
use serde_json::Value;
use shards::{Choice, Found, Tests};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// A test of the core that took longer than this, in seconds, is run by `cargo verify all` and by its name.
const LONG: f64 = 60.0;
/// What is built apart from the workspace, with a lock file of its own.
const APART: [&str; 2] = ["crates/ui-rune", "crates/plugin/tests/sample-plugin"];
const SETTINGS: [&str; 5] = ["--locked", "--config", "ci/fast-build.toml", "--config", "ci/local-tests.toml"];
/// The test built along with the programs ([`Run::binaries`]).
const LOOKUP: [&str; 4] = ["-p", "openarchistudio-i18n", "--test", "lookup"];
/// The most a build, and a part's tests together, may hold, MB. The machine's free memory is the limit before these are.
const MOST: u64 = 16000;
/// What each is expected to hold beside another, MB.
const FMT: u64 = 300;
const BUILD: u64 = 4000;
const TESTS: u64 = 2500;
/// The processors a build or a run of tests stopped for memory is tried again with.
const FEW: usize = 4;
/// The test of the documents the agents read.
const DOCS: &str = "agent_docs";
/// With more crates changed than this, their own tests don't go before the others.
const NEAR: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Part {
    Fmt,
    Objects,
    Core,
    Integration,
    Window,
    Lint,
}

/// In the order they run: what fails soonest first.
const PARTS: [(&str, Part); 6] = [
    ("fmt", Part::Fmt),
    ("objects", Part::Objects),
    ("core", Part::Core),
    ("integration", Part::Integration),
    ("window", Part::Window),
    ("lint", Part::Lint),
];

/// One build and the tests it makes.
struct Step {
    name: &'static str,
    programs: Vec<Program>,
    filters: Vec<String>,
}

impl Step {
    /// What Cargo is asked for. Whatever it is, the crates below are the same build (crates/features).
    fn select(&self, workspace: &Workspace) -> Vec<&str> {
        let packages: BTreeSet<&str> = self.programs.iter().map(|p| p.package.as_str()).collect();
        let mut args = workspace.features(packages.iter().copied());
        args.extend(packages.into_iter().flat_map(|p| ["-p", p]));
        if self.programs.iter().any(|p| p.kind == Kind::Lib) {
            args.push("--lib");
        }
        for (kind, flag) in [(Kind::Bin, "--bin"), (Kind::Test, "--test")] {
            let names: BTreeSet<&str> = self.programs.iter().filter(|p| p.kind == kind).map(|p| p.name.as_str()).collect();
            args.extend(names.into_iter().flat_map(|name| [flag, name]));
        }
        args
    }
}

/// What a run does.
struct Plan {
    /// The crates whose format to check: those whose own files changed, or all.
    fmt: BTreeSet<String>,
    steps: Vec<Step>,
    /// The crates to lint.
    lint: BTreeSet<String>,
    /// Lint the applications as they are shipped too, without what only tests ask of the crates.
    shipped: bool,
    /// Leave out the core's tests longer than `LONG`.
    quick: bool,
    /// The words that choose tests by name: each has to find one.
    named: Vec<String>,
}

fn part_of(program: &Program, core: &BTreeSet<&str>) -> Part {
    match short(&program.package) {
        "objects" | "oas" => Part::Objects,
        _ if program.package == CORE_TESTS || program.kind == Kind::Lib && core.contains(program.package.as_str()) => Part::Core,
        _ if program.kind == Kind::Test => Part::Integration,
        _ => Part::Window,
    }
}

/// What the words of the command line ask for, `changed` being what the changed files reach.
fn plan(workspace: &Workspace, words: &[String], changed: impl FnOnce() -> Result<Reach, String>) -> Result<Plan, String> {
    let (mut parts, mut crates, mut filters) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
    let (mut all, mut near) = (false, false);
    for word in words {
        // `window update` is the window's tests of updates, and `model update` two crates.
        let tests = all || near || parts.iter().any(|p| !matches!(p, Part::Fmt | Part::Lint));
        let package = workspace.packages.keys().find(|p| short(p) == word || *p == word).filter(|_| !tests);
        match PARTS.iter().find(|(name, _)| name == word) {
            _ if word == "all" => all = true,
            _ if word == "near" => near = true,
            Some((_, part)) => {
                parts.insert(*part);
            }
            None => match package {
                Some(package) => {
                    crates.insert(package.clone());
                }
                None => filters.push(word.clone()),
            },
        }
    }
    let mut named: Vec<String> = filters.iter().filter(|f| !f.starts_with('-')).cloned().collect();
    let core = workspace.core();
    let mut first = BTreeSet::new();
    let mut docs = false;
    let mut shipped = all || parts.contains(&Part::Lint);
    let mut fmt: BTreeSet<String> = workspace.packages.keys().cloned().collect();
    let (mut programs, lint): (BTreeSet<Program>, BTreeSet<String>);
    if all {
        parts.extend([Part::Fmt, Part::Lint]);
        programs = workspace.programs().cloned().collect();
        lint = workspace.packages.keys().cloned().collect();
    } else if !parts.is_empty() || !crates.is_empty() {
        programs = workspace.programs().filter(|p| parts.contains(&part_of(p, &core)) || crates.contains(&p.package)).cloned().collect();
        lint = if crates.is_empty() { workspace.packages.keys().cloned().collect() } else { crates };
    } else if !named.is_empty() && !near {
        programs = workspace.programs().cloned().collect();
        lint = BTreeSet::new();
    } else {
        let reach = changed()?;
        fmt.clone_from(&reach.near);
        shipped = reach.shipped;
        (programs, lint) = if near {
            (reach.programs.into_iter().filter(|p| reach.near.contains(&p.package)).collect(), reach.near)
        } else {
            if reach.near.len() <= NEAR {
                first = reach.near;
            }
            (reach.programs, reach.lint)
        };
        docs = reach.docs && !programs.iter().any(|p| p.label() == "core-integration");
        if !lint.is_empty() {
            parts.extend([Part::Fmt, Part::Lint]);
        }
    }
    if !named.is_empty() {
        programs.retain(|p| workspace.may_have(p, &named));
    }
    let (own, rest): (BTreeSet<Program>, _) = programs.into_iter().partition(|p| first.contains(&p.package));
    let of = |part: Part| rest.iter().filter(|p| part_of(p, &core) == part).cloned().collect();
    let mut steps = vec![Step { name: "changed", programs: own.into_iter().collect(), filters: filters.clone() }];
    steps.extend(PARTS.map(|(name, part)| Step { name, programs: of(part), filters: filters.clone() }));
    if docs {
        let programs = workspace.programs().filter(|p| p.label() == "core-integration").cloned().collect();
        steps.push(Step { name: "docs", programs, filters: vec![DOCS.to_owned()] });
        named.push(DOCS.to_owned());
    }
    steps.retain(|s| !s.programs.is_empty());
    let lint = if parts.contains(&Part::Lint) { lint } else { BTreeSet::new() };
    if !parts.contains(&Part::Fmt) {
        fmt.clear();
    }
    Ok(Plan { fmt, steps, lint, shipped, quick: !all && filters.iter().all(|f| f.starts_with('-')), named })
}

impl Plan {
    fn print(&self) {
        if !self.fmt.is_empty() {
            println!("fmt: {}", self.fmt.iter().map(|p| short(p)).collect::<Vec<_>>().join(" "));
        }
        for step in &self.steps {
            println!("{}: {}", step.name, step.programs.iter().map(Program::label).collect::<Vec<_>>().join(" "));
        }
        if !self.lint.is_empty() {
            println!("lint: {}", self.lint.iter().map(|p| short(p)).collect::<Vec<_>>().join(" "));
        }
    }
}

/// What the files changed since the last commit reach.
fn changed(workspace: &Workspace) -> Result<Reach, String> {
    let args = ["-c", "core.quotepath=false", "status", "--porcelain", "-uall"];
    let out = Command::new("git").args(args).current_dir(&workspace.root).output().map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git status: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    // A file moved away can break what it was in, too.
    Ok(workspace.reached(text.lines().filter_map(|l| l.get(3..)).flat_map(|f| f.split(" -> ")).map(|f| f.trim_matches('"'))))
}

/// What Cargo said it made of one crate: a library, or a program and where it is.
struct Made {
    folder: String,
    source: String,
    name: String,
    kind: String,
    test: bool,
    fresh: bool,
    files: Vec<String>,
    program: Option<PathBuf>,
}

/// The `compiler-artifact` messages of `cargo --message-format=json`.
fn made(root: &Path, text: &str) -> Vec<Made> {
    let from = root.to_string_lossy().replace('\\', "/") + "/";
    let inside = |v: &Value| v.as_str().unwrap_or_default().replace('\\', "/").trim_start_matches(&from).to_owned();
    let messages = text.lines().filter(|l| l.starts_with('{')).filter_map(|l| serde_json::from_str::<Value>(l).ok());
    messages
        .filter(|m| m["reason"] == "compiler-artifact")
        .map(|m| Made {
            folder: inside(&m["manifest_path"]).trim_end_matches("Cargo.toml").to_owned(),
            source: inside(&m["target"]["src_path"]),
            name: m["target"]["name"].as_str().unwrap_or_default().to_owned(),
            kind: m["target"]["kind"][0].as_str().unwrap_or_default().to_owned(),
            test: m["profile"]["test"] == true,
            fresh: m["fresh"] == true,
            files: m["filenames"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_owned)).collect(),
            program: m["executable"].as_str().map(PathBuf::from),
        })
        .collect()
}

/// The lines of a log that say what is wrong, or its end.
fn wrong(text: &str) -> String {
    let is =
        |l: &&str| l.starts_with("error") || l.contains(": error") || l.contains(".rs:") && (l.contains("warning") || l.contains("-->"));
    let mut lines: Vec<&str> = text.lines().filter(is).take(40).collect();
    if lines.is_empty() {
        lines = text.lines().rev().take(5).collect();
        lines.reverse();
    }
    lines.iter().map(|l| format!("\n         {}", l.chars().take(300).collect::<String>())).collect()
}

/// What Cargo printed, the most it held, MB, and its processor time, seconds.
struct Said {
    out: String,
    peak: u64,
    cpu: f64,
}

struct Run {
    workspace: Workspace,
    core: BTreeSet<String>,
    out: PathBuf,
    room: Room,
    load: Arc<Load>,
    quick: bool,
    named: Vec<String>,
    /// Those of `named` that found a test.
    matched: Mutex<BTreeSet<String>>,
    bad: Mutex<BTreeSet<String>>,
    /// One part's tests at a time.
    testing: Mutex<()>,
    /// The files made of each crate's target by the builds before, to find one built twice.
    known: Mutex<BTreeMap<(String, String, bool), Vec<String>>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Run {
    fn say(&self, name: &str, ok: bool, text: &str) {
        println!("{} {name}: {text}", if ok { "ok    " } else { "FAILED" });
        if !ok {
            locked(&self.bad).insert(name.to_owned());
        }
    }

    /// Cargo's `command` with `args`. Its threads follow what the machine has to spare. Stopped for memory, it goes on from what it had
    /// built with a few of them.
    fn cargo(&self, name: &str, command: &str, args: &[&str], takes: u64) -> Result<Said, String> {
        let log = self.out.join(format!("{name}.txt"));
        let _building = self.load.building();
        let mut again = false;
        loop {
            let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
            cargo.arg(command).args(args).current_dir(&self.workspace.root).env("CARGO_INCREMENTAL", "1");
            self.load.share(&mut cargo);
            let place = self.room.enter(name, MOST, takes, again)?;
            self.load.begin(guard::free()?);
            let done = self.room.run(&mut cargo, Some(&log), &place, None).map_err(|e| format!("cargo: {e}"));
            drop(place);
            self.load.settle();
            self.load.narrow(None);
            let done = done?;
            let read = |path: &Path| String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned();
            match done.stopped {
                Some(why) if !again => {
                    println!("       {name} was stopped: {why}; again with fewer threads");
                    self.load.narrow(Some(FEW));
                    again = true;
                }
                Some(why) => return Err(format!("stopped: {why}; close other programs or try again: what was built is kept")),
                None if done.ok => return Ok(Said { out: read(&log.with_extension("out")), peak: done.peak, cpu: done.cpu }),
                None => return Err(wrong(&read(&log))),
            }
        }
    }

    /// The test programs of `step`.
    fn built(&self, step: &Step) -> Vec<(Program, PathBuf)> {
        let start = Instant::now();
        let mut args = vec!["--no-run", "--message-format=json-render-diagnostics"];
        args.extend(SETTINGS);
        args.extend(step.select(&self.workspace));
        let result = self.cargo(step.name, "test", &args, BUILD);
        let took = start.elapsed().as_secs_f64();
        let said = match result {
            Ok(said) => said,
            Err(e) => {
                self.say(step.name, false, &format!("after {took:.1} s: {e}"));
                return Vec::new();
            }
        };
        let made = made(&self.workspace.root, &said.out);
        let packages = &self.workspace.packages;
        let compiled: BTreeSet<&str> = made
            .iter()
            .filter(|m| !m.fresh)
            .filter_map(|m| packages.values().find(|p| p.folder == m.folder))
            .map(|p| short(&p.name))
            .collect();
        let compiled = if compiled.is_empty() { "nothing compiled".to_owned() } else { compiled.into_iter().collect::<Vec<_>>().join(" ") };
        println!("       {} built in {took:.1} s, {} MB at most, {:.0} s of processor time: {compiled}", step.name, said.peak, said.cpu);
        self.twice(step.name, &made);
        let built = |p: &&Program| {
            let program = made.iter().find(|m| m.test && m.source == p.source && m.program.is_some());
            if program.is_none() {
                self.say(step.name, false, &format!("Cargo made no {}: see target/verify/{}.txt", p.label(), step.name));
            }
            program.and_then(|m| m.program.clone())
        };
        step.programs.iter().filter_map(|p| Some((p.clone(), built(&p)?))).collect()
    }

    /// Says which crates this build made anew though an earlier one had just made them, with other features or settings.
    fn twice(&self, step: &str, made: &[Made]) {
        let mut now: BTreeMap<(String, String, bool), (Vec<String>, bool)> = BTreeMap::new();
        for m in made.iter().filter(|m| m.kind != "custom-build") {
            let entry = now.entry((m.folder.clone(), m.name.clone(), m.test)).or_default();
            entry.0.extend(m.files.iter().cloned());
            entry.1 |= !m.fresh;
        }
        let mut known = locked(&self.known);
        let mut again = Vec::new();
        for (key, (files, compiled)) in now {
            let before = known.entry(key.clone()).or_default();
            if compiled && !before.is_empty() && !files.iter().any(|f| before.contains(f)) {
                again.push(key.1);
            }
            before.extend(files);
        }
        if !again.is_empty() {
            println!("note   built once more for {step}, with other features: {} (crates/features/CLAUDE.md)", again.join(" "));
        }
    }

    /// The format of `packages`, each a program of its own: one for all would read them one after another.
    fn formatted(&self, packages: &BTreeSet<String>) {
        let start = Instant::now();
        let logs = self.out.join("fmt");
        let check = |package: &str, place: &Place| -> Result<bool, String> {
            let _thread = self.load.take(1)?;
            let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
            cargo.args(["fmt", "--check", "-p", package]).current_dir(&self.workspace.root);
            let log = logs.join(format!("{}.txt", short(package)));
            let done = self.room.run(&mut cargo, Some(&log), place, None).map_err(|e| format!("cargo: {e}"))?;
            done.stopped.map_or(Ok(done.ok), |why| Err(format!("stopped: {why}")))
        };
        let all = || -> Result<Vec<&str>, String> {
            std::fs::create_dir_all(&logs).map_err(|e| format!("{}: {e}", logs.display()))?;
            let place = self.room.enter("fmt", MOST, FMT, false)?;
            let (check, place) = (&check, &place);
            std::thread::scope(|scope| {
                let runs: Vec<_> = packages.iter().map(|p| (short(p), scope.spawn(move || check(p, place)))).collect();
                let ends =
                    runs.into_iter().map(|(name, run)| (name, run.join().unwrap_or_else(|_| Err(format!("{name} was not checked")))));
                ends.filter_map(|(name, end)| end.map(|ok| (!ok).then_some(name)).transpose()).collect()
            })
        };
        match all() {
            Ok(bad) if bad.is_empty() => self.say("fmt", true, &format!("{:.1} s", start.elapsed().as_secs_f64())),
            Ok(bad) => self.say("fmt", false, &format!("run cargo fmt: {}", bad.join(" "))),
            Err(e) => self.say("fmt", false, &e),
        }
    }

    fn linted(&self, plan: &Plan) {
        let start = Instant::now();
        let lint = |name: &str, select: &[&str]| {
            let args = [&["--message-format=short", "--keep-going"], &SETTINGS[..], select, &["--", "-D", "warnings"]].concat();
            self.cargo(name, "clippy", &args, BUILD)
        };
        let packages: Vec<&str> = if plan.lint.len() == self.workspace.packages.len() {
            vec!["--workspace"]
        } else {
            plan.lint.iter().flat_map(|p| ["-p", p]).collect()
        };
        let twins = self.workspace.features(plan.lint.iter().map(String::as_str));
        let mut result = lint("lint", &[&["--all-targets"], &twins[..], &packages[..]].concat());
        if plan.shipped {
            self.locks();
            result = result.and_then(|a| {
                let b = lint("lint-shipped", &["-p", "openarchistudio", "-p", "openarchistudio-cli"])?;
                Ok(Said { out: b.out, peak: a.peak.max(b.peak), cpu: a.cpu + b.cpu })
            });
        }
        let took = start.elapsed().as_secs_f64();
        match result {
            Ok(said) => self.say("lint", true, &format!("{took:.1} s, {} MB at most", said.peak)),
            Err(e) => self.say("lint", false, &format!("after {took:.1} s: {e}")),
        }
    }

    /// Whether the lock files beside the workspace's own have what its crates need now: their builds are `--locked`, and no one notices here.
    fn locks(&self) {
        let host = Command::new("rustc").arg("-vV").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        let host = host.unwrap_or_default().lines().find_map(|l| l.strip_prefix("host: ").map(str::to_owned)).unwrap_or_default();
        for folder in APART {
            let manifest = format!("{folder}/Cargo.toml");
            let args =
                ["metadata", "--locked", "--offline", "--format-version", "1", "--filter-platform", &host, "--manifest-path", &manifest];
            let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
            let said = cargo.args(args).current_dir(&self.workspace.root).output();
            // Where its libraries were never fetched nothing can be told, and nothing is.
            if said.is_ok_and(|s| !s.status.success() && String::from_utf8_lossy(&s.stderr).contains("--locked was passed")) {
                let how = format!("run cargo metadata --offline --filter-platform {host} --manifest-path {manifest}");
                self.say("lock", false, &format!("{folder}/Cargo.lock is older than the crates it names: {how}"));
            }
        }
    }

    /// The tests of `programs`, all sharing the processors.
    fn tested(&self, step: &Step, programs: &[(Program, PathBuf)]) {
        let _turn = locked(&self.testing);
        let mut sets = Vec::new();
        for (program, path) in programs {
            let Some(package) = self.workspace.packages.get(&program.package) else { continue };
            let core = self.core.contains(&program.package) || program.package == CORE_TESTS;
            let choice = Choice { longest: if self.quick && core { LONG } else { f64::INFINITY }, filters: &step.filters };
            let label = program.label();
            match Tests::of(path, &self.workspace.root.join(&package.folder), &self.out.join(&label), &choice) {
                Ok(Found::Some(tests)) => {
                    locked(&self.matched).extend(self.named.iter().filter(|n| tests.has(n)).cloned());
                    sets.push((label, tests));
                }
                Ok(Found::Long(n)) => println!("note   {label}: its {n} tests are longer than {LONG} s each, left to `cargo verify all`"),
                Ok(Found::Nothing) => {}
                Err(e) => self.say(&label, false, &e),
            }
        }
        if sets.is_empty() {
            return;
        }
        let name = format!("{} tests", step.name);
        for again in [false, true] {
            let place = match self.room.enter(&name, MOST, TESTS, again) {
                Ok(place) => place,
                Err(e) => return self.say(&name, false, &e),
            };
            std::thread::scope(|scope| {
                for (label, tests) in &sets {
                    let place = &place;
                    scope.spawn(move || self.share(label, tests, place));
                }
            });
            let (stopped, peak, cpu) = place.said();
            sets.retain(|(_, tests)| tests.left());
            match stopped {
                Some(why) if !again => {
                    println!("       {name} were stopped: {why}; what is left again with fewer processes");
                    self.load.narrow(Some(FEW));
                }
                Some(why) => self.say(&name, false, &format!("stopped: {why}")),
                None => {
                    println!("       {name}: {peak} MB at most, {cpu:.0} s of processor time");
                    break;
                }
            }
        }
        self.load.narrow(None);
    }

    fn share(&self, label: &str, tests: &Tests, place: &Place) {
        tests.run(place, &self.load);
        // What a stop left goes on in the next run; what is left without one could not be run.
        if !(tests.left() && place.stopped()) {
            let report = tests.report();
            let bad: String = report.bad.iter().map(|line| format!("\n         {line}")).collect();
            self.say(label, bad.is_empty(), &(report.text + &bad));
        }
    }

    /// Asks for the small public translation test alongside the binaries: with a test in the selection Cargo gives the crates the
    /// features the tests' builds have, so these are the same crates. Cargo only builds the test here.
    fn binaries(&self, targets: &[String]) -> Result<bool, String> {
        let both = [("desktop", "openarchistudio", "OpenArchiStudio"), ("cli", "openarchistudio-cli", "openarchistudio-cli")];
        let bins: Vec<_> = both.iter().filter(|(name, ..)| targets.is_empty() || targets.iter().any(|t| t == name)).collect();
        if bins.is_empty() || targets.iter().any(|t| both.iter().all(|(name, ..)| t != name)) {
            return Err("cargo verify build [desktop|cli]".to_owned());
        }
        let mut args = Vec::from(SETTINGS);
        args.extend(LOOKUP);
        args.push("--message-format=short");
        for (_, package, bin) in &bins {
            args.extend(["-p", *package, "--bin", *bin]);
        }
        let start = Instant::now();
        let said = self.cargo("build", "build", &args, BUILD)?;
        let names: Vec<_> = bins.iter().map(|(.., bin)| *bin).collect();
        println!("ok     build: {} in {:.1} s, {} MB at most", names.join(", "), start.elapsed().as_secs_f64(), said.peak);
        Ok(true)
    }

    fn all(&self, plan: &Plan) {
        std::thread::scope(|scope| {
            if !plan.fmt.is_empty() {
                scope.spawn(|| self.formatted(&plan.fmt));
            }
            for step in &plan.steps {
                let programs = self.built(step);
                if !programs.is_empty() {
                    scope.spawn(move || self.tested(step, &programs));
                }
            }
            if !plan.lint.is_empty() {
                self.linted(plan);
            }
        });
    }
}

/// Any program under the guard, its output the caller's. It takes its turn as every check does; a `cargo verify` it starts goes on in it.
fn within(args: &[String]) -> Result<bool, String> {
    let [memory, program, rest @ ..] = args else { return Err("within MEGABYTES PROGRAM [ARGUMENT ...]".into()) };
    let memory = memory.parse().map_err(|_| format!("`{memory}` is no number of megabytes"))?;
    let turn = turn::take(&format!("within {memory} {program}"))?;
    let room = Room::new(None);
    let place = room.enter(program, memory, memory, true)?;
    let start = Instant::now();
    let mut command = Command::new(program);
    turn.share(command.args(rest));
    let done = room.run(&mut command, None, &place, None).map_err(|e| format!("{program}: {e}"))?;
    eprintln!("{program}: {:.1} s, {:.0} s of processor time, {} MB at most", start.elapsed().as_secs_f64(), done.cpu, done.peak);
    match done.stopped {
        Some(why) => Err(format!("{program} was stopped: {why}")),
        None => Ok(done.ok),
    }
}

/// The repository, without Windows' `\\?\`, which some of the tools started here don't take.
fn root() -> Result<PathBuf, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().map_err(|e| e.to_string())?;
    Ok(PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\")))
}

fn verify(args: &[String]) -> Result<bool, String> {
    let build = args.first().is_some_and(|a| a == "build");
    let only = args.first().is_some_and(|a| a == "plan");
    // First its turn: the files may change while it waits.
    let _turn = if only { None } else { Some(turn::take(&args.join(" "))?) };
    let workspace = Workspace::read(&root()?)?;
    let words = if build { &[] } else { args.get(usize::from(only)..).unwrap_or_default() };
    let plan = if build { None } else { Some(plan(&workspace, words, || changed(&workspace))?) };
    if let Some(plan) = plan.as_ref().filter(|_| only) {
        plan.print();
        return Ok(true);
    }
    let out = workspace.root.join("target").join("verify");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let load = Arc::new(Load::new(std::thread::available_parallelism().map_or(4, usize::from))?);
    let run = Run {
        core: workspace.core().into_iter().map(str::to_owned).collect(),
        workspace,
        out,
        room: Room::new(Some(load.clone())),
        load,
        quick: plan.as_ref().is_some_and(|p| p.quick),
        named: plan.as_ref().map(|p| p.named.clone()).unwrap_or_default(),
        matched: Mutex::default(),
        bad: Mutex::default(),
        testing: Mutex::default(),
        known: Mutex::default(),
    };
    let Some(plan) = plan else { return run.binaries(&args[1..]) };
    if plan.steps.is_empty() && plan.fmt.is_empty() && plan.lint.is_empty() {
        if words.is_empty() || words == ["near"] {
            println!("nothing changed that a check covers");
            return Ok(true);
        }
        return Err(format!("no tests matched {}", words.join(" ")));
    }
    let start = Instant::now();
    run.all(&plan);
    let mut bad: Vec<String> = locked(&run.bad).iter().cloned().collect();
    let matched = locked(&run.matched).clone();
    bad.extend(run.named.iter().filter(|n| !matched.contains(*n)).map(|n| format!("no tests matched {n}")));
    let end = if bad.is_empty() { "all passed".to_owned() } else { format!("FAILED: {}", bad.join(", ")) };
    println!("{end} in {:.1} s", start.elapsed().as_secs_f64());
    Ok(bad.is_empty())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("within") => within(&args[1..]),
        _ => verify(&args),
    };
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(words: &[&str], files: &[&str]) -> Plan {
        let workspace = Workspace::read(&root().unwrap()).unwrap();
        let words: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
        plan(&workspace, &words, || Ok(workspace.reached(files.iter().copied()))).unwrap()
    }

    fn steps(plan: &Plan) -> Vec<(&str, Vec<String>)> {
        plan.steps.iter().map(|s| (s.name, s.programs.iter().map(Program::label).collect())).collect()
    }

    #[test]
    fn everything_is_every_program_once() {
        let workspace = Workspace::read(&root().unwrap()).unwrap();
        let all = asked(&["all"], &[]);
        assert!(all.shipped && !all.quick && all.lint.len() == workspace.packages.len() && all.fmt == all.lint);
        let programs: Vec<&Program> = all.steps.iter().flat_map(|s| &s.programs).collect();
        assert_eq!(programs.len(), workspace.programs().count());
        assert_eq!(programs.iter().collect::<BTreeSet<_>>().len(), programs.len());
        assert_eq!(steps(&all).iter().map(|s| s.0).collect::<Vec<_>>(), ["objects", "core", "integration", "window"]);
    }

    #[test]
    fn a_changed_crates_own_tests_go_first() {
        let model = asked(&[], &["crates/model/src/model.rs"]);
        assert_eq!(steps(&model)[0], ("changed", vec!["model-lib".to_owned()]));
        assert!(model.fmt.iter().eq(["openarchistudio-model"]) && model.quick && steps(&model).iter().any(|(name, _)| *name == "window"));
        let near = asked(&["near"], &["crates/model/src/model.rs"]);
        assert_eq!(steps(&near).len(), 1);
        assert_eq!(near.lint, BTreeSet::from(["openarchistudio-model".to_owned()]));
        let docs = asked(&[], &["docs/status.md"]);
        assert_eq!(steps(&docs), [("docs", vec!["core-integration".to_owned()])]);
        assert!(docs.fmt.is_empty() && docs.lint.is_empty() && docs.steps[0].filters == ["agent_docs"]);
    }

    #[test]
    fn words_name_parts_crates_and_tests() {
        assert_eq!(steps(&asked(&["model", "drawing"], &[])), [("core", vec!["drawing-lib".to_owned(), "model-lib".to_owned()])]);
        let window = asked(&["window", "update"], &[]);
        assert!(window.steps[0].filters == ["update"] && steps(&window)[0].1.contains(&"ui-egui-lib".to_owned()));
        let test = asked(&["hostile_params_never_panic"], &[]);
        assert!(!test.quick && test.fmt.is_empty() && steps(&test).iter().flat_map(|s| &s.1).any(|l| l == "core-tests-engine"));
        let lint = asked(&["lint"], &[]);
        assert!(lint.steps.is_empty() && !lint.lint.is_empty() && lint.shipped);
        assert!(asked(&[], &["crates/geometry/Cargo.toml"]).shipped && !asked(&[], &["crates/geometry/src/lib.rs"]).shipped);
        let workspace = Workspace::read(&root().unwrap()).unwrap();
        let select = |word: &str| asked(&[word], &[]).steps[0].select(&workspace).join(" ");
        assert_eq!(select("model"), "--features oracles -p openarchistudio-model --lib");
        assert_eq!(select("archicad"), "-p openarchistudio-archicad --lib");
        assert_eq!(asked(&["model", "a_row", "-slow"], &[]).named, ["a_row"]);
        assert!(!asked(&["model", "a_row"], &[]).quick && asked(&["model", "-slow"], &[]).quick);
    }

    /// Each selection of tests and programs gets the same build of a crate, so that one after another builds nothing again. Where this
    /// fails, crates/features/CLAUDE.md says what to do.
    #[test]
    fn every_selection_shares_the_builds_of_the_crates() {
        use std::hash::{DefaultHasher, Hash, Hasher};
        /// What a unit is built from, all under it too.
        fn made_of(units: &[Value], at: usize, known: &mut BTreeMap<usize, u64>) -> u64 {
            if let Some(hash) = known.get(&at) {
                return *hash;
            }
            let unit = &units[at];
            // A profile's name builds nothing.
            let mut profile = unit["profile"].clone();
            profile["name"] = Value::Null;
            let mut hash = DefaultHasher::new();
            for what in [&unit["pkg_id"], &unit["target"], &unit["mode"], &unit["platform"], &unit["features"], &profile] {
                what.to_string().hash(&mut hash);
            }
            let mut on: Vec<(String, u64)> = unit["dependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|d| (d["extern_crate_name"].to_string(), made_of(units, d["index"].as_u64().unwrap() as usize, known)))
                .collect();
            on.sort();
            on.hash(&mut hash);
            known.insert(at, hash.finish());
            hash.finish()
        }
        let workspace = Workspace::read(&root().unwrap()).unwrap();
        let mut asks: Vec<(&str, Vec<String>)> = Vec::new();
        let own = |args: Vec<&str>| args.into_iter().map(str::to_owned).collect::<Vec<_>>();
        for step in &asked(&["all"], &[]).steps {
            asks.push(("test", own(step.select(&workspace))));
        }
        for word in ["geometry", "model", "core", "archicad", "core-tests", "ui-egui", "cowork", "openarchistudio"] {
            asks.push(("test", own(asked(&[word], &[]).steps[0].select(&workspace))));
        }
        asks.push(("build", own([&LOOKUP[..], &["-p", "openarchistudio", "--bin", "OpenArchiStudio"]].concat())));
        asks.push(("build", own([&LOOKUP[..], &["-p", "openarchistudio-cli", "--bin", "openarchistudio-cli"]].concat())));
        let graph = |(command, args): &(&str, Vec<String>)| {
            let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
            cargo.arg(command).args(SETTINGS).args(args).args(["-Zunstable-options", "--unit-graph"]);
            let out = cargo.env("RUSTC_BOOTSTRAP", "1").env("CARGO_INCREMENTAL", "1").current_dir(&workspace.root).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["units"].as_array().unwrap().clone()
        };
        let mut found: BTreeMap<String, BTreeMap<u64, String>> = BTreeMap::new();
        for ask in &asks {
            let (units, mut known) = (graph(ask), BTreeMap::new());
            for (at, unit) in units.iter().enumerate() {
                // Cargo gives this to what a program is made of and not to what only macros use, and the graph doesn't tell.
                assert_ne!(unit["profile"]["lto"], "off", "ci/local-tests.toml says it with a flag");
                let name = unit["target"]["name"].as_str().unwrap();
                if unit["mode"] == "build" && unit["target"]["kind"][0] == "lib" && name.starts_with("openarchistudio") {
                    found.entry(name.to_owned()).or_default().entry(made_of(&units, at, &mut known)).or_insert_with(|| ask.1.join(" "));
                }
            }
        }
        // The catalogs' reader is built for the build scripts too, with more in it. The rule of who may reach the network keeps the command
        // line from asking for the updater's fake one.
        for more in ["openarchistudio_i18n", "openarchistudio_update", "openarchistudio_plugin"] {
            let builds = found.remove(more);
            assert!(builds.as_ref().is_some_and(|b| b.len() <= 2), "{more}: {builds:?}");
        }
        let twice: Vec<_> = found.iter().filter(|(_, builds)| builds.len() > 1).collect();
        assert!(found.len() > 15 && twice.is_empty(), "built more than one way: {twice:#?}");
    }

    #[test]
    fn what_cargo_made_is_read_from_its_messages() {
        let root = root().unwrap();
        let at = |path: &str| serde_json::to_string(&root.join(path).to_string_lossy()).unwrap();
        let text = format!(
            "{{\"reason\":\"compiler-artifact\",\"manifest_path\":{},\"target\":{{\"kind\":[\"lib\"],\"name\":\"openarchistudio_model\",\"src_path\":{}}},\
             \"profile\":{{\"test\":true}},\"filenames\":[\"a.exe\"],\"executable\":\"a.exe\",\"fresh\":false}}\n{{\"reason\":\"build-finished\"}}\n",
            at("crates/model/Cargo.toml"),
            at("crates/model/src/lib.rs"),
        );
        let made = made(&root, &text);
        assert_eq!((made.len(), made[0].folder.as_str(), made[0].source.as_str()), (1, "crates/model/", "crates/model/src/lib.rs"));
        assert!(made[0].test && !made[0].fresh && made[0].program == Some("a.exe".into()));
    }

    #[test]
    fn what_is_wrong_is_found_in_a_log() {
        let text = "   Compiling a\nerror[E0308]: mismatched types\n --> crates/a/src/lib.rs:3:5\n  |\n3 | x\nwarning: unused";
        assert_eq!(wrong(text), "\n         error[E0308]: mismatched types\n          --> crates/a/src/lib.rs:3:5");
        assert_eq!(wrong("one\ntwo"), "\n         one\n         two");
    }
}
