//! `cargo verify`: the checks of a change, as fast as this machine does them without running out of memory.
//!
//! ```text
//! cargo verify                    what the files changed since the last commit can break
//! cargo verify all                everything a commit needs
//! cargo verify build [desktop|cli]    local binaries sharing the test cache (both by default)
//! cargo verify window dock::      one or more of: fmt objects integration window core lint; other words choose tests by name,
//!                                 and with a minus before them leave tests out
//! cargo verify within 5000 PROGRAM ARGUMENTS...    any program, stopped when it and what it starts hold more than 5000 MB
//! ```
//!
//! Builds run one after another and each one's tests beside the next build. Every build has the settings of `ci/fast-build.toml`
//! and `ci/local-tests.toml` and keeps the compiler's incremental state, so a second run builds only what the change reaches.
mod guard;
mod shards;

use guard::Room;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

const CORE: &str = "openarchistudio-core";
/// The tests that drive the core from outside. They ask it to hold what it works out to the whole computation, so a selection with
/// them builds the core with that: the applications' builds leave them out.
const CORE_TESTS: &str = "openarchistudio-core-tests";
/// A core test that took longer than this, in seconds, is run by `cargo verify all` and by its name.
const LONG: f64 = 60.0;
const SETTINGS: [&str; 5] = ["--locked", "--config", "ci/fast-build.toml", "--config", "ci/local-tests.toml"];
const CORE_PROFILE: &str = "ci/core-tests.toml";
/// With this much free above the reserve, MB, a build runs all its threads.
const ROOMY: u64 = 12500;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Part {
    Fmt,
    Objects,
    Integration,
    Window,
    Core,
    Lint,
}

/// In the order they run: what fails soonest first.
const PARTS: [(&str, Part); 6] = [
    ("fmt", Part::Fmt),
    ("objects", Part::Objects),
    ("integration", Part::Integration),
    ("window", Part::Window),
    ("core", Part::Core),
    ("lint", Part::Lint),
];

struct Build {
    /// What its log is called.
    name: &'static str,
    /// What Cargo is asked for. All but the translator's and the core's own tests select the whole workspace: Cargo gives each
    /// selection of packages its own features, and so its own build of the core.
    select: &'static [&'static str],
    /// The most memory the build takes, MB.
    memory: u64,
    /// The most memory its tests take together, MB.
    tests: u64,
}

/// A part's builds, one after another: two of the core at once would take twice the memory.
fn builds(part: Part) -> &'static [Build] {
    match part {
        Part::Objects => &[Build { name: "objects", select: &["-p", "openarchistudio-objects"], memory: 5000, tests: 3000 }],
        Part::Integration => {
            &[Build { name: "integration", select: &["--workspace", "--exclude", CORE_TESTS, "--test", "*"], memory: 15000, tests: 4000 }]
        }
        Part::Window => &[Build {
            name: "window",
            select: &["--workspace", "--exclude", CORE, "--exclude", CORE_TESTS, "--lib", "--bins"],
            memory: 15000,
            tests: 10000,
        }],
        Part::Core => &[
            Build { name: "core-tests", select: &["--config", CORE_PROFILE, "-p", CORE_TESTS], memory: 16000, tests: 12000 },
            Build { name: "core", select: &["--config", CORE_PROFILE, "-p", CORE, "--lib"], memory: 16000, tests: 12000 },
        ],
        Part::Fmt | Part::Lint => &[],
    }
}

/// The parts a changed file can break.
fn reached(file: &str) -> &'static [Part] {
    use Part::{Core, Integration, Lint, Objects, Window};
    let within = |folders: &[&str]| folders.iter().any(|f| file.starts_with(f));
    if file.ends_with(".md") {
        // The test of the agent docs reads them.
        return &[Integration];
    }
    if within(&["crates/ui-rune/", "docs/", "samples/", "packaging/", ".github/"]) {
        return &[];
    }
    if file == CORE_PROFILE {
        return &[Core];
    }
    // These sources are only linked into the core's tests. Integration and the desktop use the library.
    if within(&["crates/test-support/", "crates/core-tests/"])
        || file.starts_with("crates/core/src/") && (file.ends_with("/tests.rs") || file.ends_with("_tests.rs") || file.contains("/tests/"))
    {
        return &[Core, Lint];
    }
    if within(&["crates/object-library/"]) {
        return &[Objects, Integration, Lint];
    }
    if within(&["crates/core/tests/", "crates/i18n/tests/", "apps/openarchistudio-cli/"]) {
        return &[Integration, Lint];
    }
    if within(&["crates/ui-egui/", "translations/ui/", "apps/openarchistudio/"]) {
        return &[Window, Lint];
    }
    if within(&[
        "crates/core/",
        "crates/oas/",
        "crates/i18n/",
        "translations/",
        "data/",
        "assets/",
        "Cargo.",
        "ci/",
        ".cargo/",
        "clippy.toml",
    ]) {
        return &[Objects, Integration, Window, Core, Lint];
    }
    if within(&["crates/"]) {
        return &[Integration, Window, Lint];
    }
    &[]
}

fn changed(root: &Path) -> Result<BTreeSet<Part>, String> {
    let out = Command::new("git").args(["status", "--porcelain", "-uall"]).current_dir(root).output().map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git status: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let files = text.lines().filter_map(|l| l.get(3..)).map(|f| f.rsplit(" -> ").next().unwrap_or(f).trim_matches('"'));
    let mut parts: BTreeSet<Part> = files.flat_map(reached).copied().collect();
    if parts.contains(&Part::Lint) {
        parts.insert(Part::Fmt);
    }
    Ok(parts)
}

struct Run {
    root: PathBuf,
    out: PathBuf,
    room: Room,
    jobs: usize,
    build_jobs: usize,
    matched: AtomicBool,
    filters: Vec<String>,
    /// Leave out the core's tests longer than `LONG`.
    quick: bool,
    bad: Mutex<BTreeSet<String>>,
    /// Only one group of test processes shares the workers at a time.
    testing: Mutex<()>,
    /// The parts whose build made the core as a library again.
    cores: Mutex<Vec<String>>,
}

/// The lines of a log that say what is wrong, or its end.
fn wrong(text: &str) -> String {
    let is = |l: &&str| l.starts_with("error") || l.contains(": error") || l.contains(".rs:") && l.contains("warning");
    let mut lines: Vec<&str> = text.lines().filter(is).take(40).collect();
    if lines.is_empty() {
        lines = text.lines().rev().take(5).collect();
        lines.reverse();
    }
    lines.iter().map(|l| format!("\n         {}", l.chars().take(300).collect::<String>())).collect()
}

impl Run {
    /// Ask for the small public translation test alongside the binaries. This selects the same dev dependencies as the
    /// integration and window builds, down to the proc macros used by the core. Cargo only builds the test here.
    fn binaries(&self, targets: &[String]) -> Result<bool, String> {
        let mut args = Vec::from(SETTINGS);
        args.extend(["--workspace", "--exclude", CORE_TESTS, "--test", "lookup", "--message-format=short"]);
        let bins: &[&str] = match targets {
            [] => &["OpenArchiStudio", "openarchistudio-cli"],
            [target] if target == "desktop" => &["OpenArchiStudio"],
            [target] if target == "cli" => &["openarchistudio-cli"],
            _ => return Err("cargo verify build [desktop|cli]".to_owned()),
        };
        for bin in bins {
            args.extend(["--bin", *bin]);
        }
        let start = Instant::now();
        let (_, peak) = self.cargo("build", 15000, &[12, 4], "build", &args)?;
        println!("ok     build: {} in {:.1} s, {peak} MB at most", bins.join(", "), start.elapsed().as_secs_f64());
        Ok(true)
    }

    fn say(&self, name: &str, ok: bool, text: &str) {
        println!("{} {name}: {text}", if ok { "ok    " } else { "FAILED" });
        if !ok {
            self.bad.lock().unwrap_or_else(PoisonError::into_inner).insert(name.to_owned());
        }
    }

    /// A hint for memory admission only. Cargo always decides whether the program needs to be rebuilt.
    fn warm_core(&self, log: &Path) -> bool {
        let modified = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
        let Some(last) = modified(log) else { return false };
        if [
            CORE_PROFILE,
            "ci/local-tests.toml",
            "ci/fast-build.toml",
            "Cargo.toml",
            "Cargo.lock",
            "crates/core/Cargo.toml",
            "crates/test-support/Cargo.toml",
        ]
        .iter()
        .any(|file| modified(&self.root.join(file)).is_some_and(|changed| changed > last))
        {
            return false;
        }
        std::fs::read_to_string(log).is_ok_and(|text| text.lines().filter_map(program).any(|p| self.root.join(p).is_file()))
    }

    /// Cargo's `command` with `args`, in at most `memory` MB: what it printed and the most it held, or what went wrong. It is
    /// tried with the first of `threads`, and with the next where that took more memory.
    fn cargo(&self, name: &str, memory: u64, threads: &[usize], command: &str, args: &[&str]) -> Result<(String, u64), String> {
        let log = self.out.join(format!("{name}.txt"));
        let mut left = threads.iter();
        let mut cold = name.starts_with("core") && !self.warm_core(&log);
        loop {
            // A cold core can fill memory even before the parallel code generation starts. Reducing -j alone won't
            // help then. Wait for room before paying for that work, including after an interrupted compilation.
            let room = if cold { self.room.starting_at(10600) } else { self.room.clone() };
            let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
            cargo.arg(command).current_dir(&self.root).env("CARGO_INCREMENTAL", "1");
            if let Some(n) = left.next() {
                // What a build holds with all its threads, not the most it may take.
                let jobs = if room.available()? < memory.min(ROOMY) { (*n).div_ceil(3) } else { *n };
                cargo.args(["-j", &jobs.min(self.build_jobs).to_string()]);
            }
            let done = room.run(name, cargo.args(args), Some(&log), memory, None)?;
            let text = String::from_utf8_lossy(&std::fs::read(&log).unwrap_or_default()).into_owned();
            match done.stopped {
                Some(why) if left.len() > 0 => {
                    cold = name.starts_with("core");
                    println!("       {name} was stopped: {why}; again with fewer threads");
                }
                Some(why) => return Err(format!("stopped: {why}; close other programs or try again: what was built is kept")),
                None if done.ok => return Ok((text, done.peak)),
                None => return Err(wrong(&text)),
            }
        }
    }

    fn built(&self, b: &Build) -> Vec<PathBuf> {
        let start = Instant::now();
        let mut args = vec!["--no-run", "--message-format=short"];
        args.extend(SETTINGS.iter().chain(b.select));
        let result = self.cargo(b.name, b.memory, &[12, 4], "test", &args).and_then(|(text, peak)| {
            if text.contains("Compiling openarchistudio-core ") {
                self.cores.lock().unwrap_or_else(PoisonError::into_inner).push(b.name.to_owned());
            }
            let programs: Vec<_> = text.lines().filter_map(program).map(|p| self.root.join(p)).collect();
            if programs.is_empty() {
                Err(format!("Cargo listed no test programs. See target/verify/{}.txt", b.name))
            } else {
                Ok((programs, peak))
            }
        });
        let took = start.elapsed().as_secs_f64();
        match result {
            Ok((programs, peak)) => {
                println!("       {} built in {took:.1} s, {peak} MB at most", b.name);
                programs
            }
            Err(e) => {
                self.say(b.name, false, &format!("after {took:.1} s: {e}"));
                Vec::new()
            }
        }
    }

    /// Formatting and Clippy.
    fn checked(&self, name: &str, part: Part) {
        let start = Instant::now();
        let result = if part == Part::Fmt {
            self.cargo(name, 500, &[], "fmt", &["--check"]).map_err(|_| "run cargo fmt".to_owned())
        } else {
            // The core with its tests takes most, so it goes last and alone. The other targets are what the tests build, and the
            // plain libraries aren't: they have the features no test asks for.
            let lint = |select: &[&str], threads: usize| {
                let start = ["--message-format=short", "--keep-going", "--all-targets"];
                self.cargo(name, 14000, &[threads, 1], "clippy", &[&start, &SETTINGS[..], select, &["--", "-D", "warnings"]].concat())
            };
            lint(&["--workspace", "--exclude", CORE, "--exclude", CORE_TESTS], 8)
                .and_then(|_| lint(&["--workspace", "--exclude", CORE_TESTS], 4))
                .and_then(|_| lint(&["-p", CORE_TESTS], 4))
        };
        let took = start.elapsed().as_secs_f64();
        match result {
            Ok(_) => self.say(name, true, &format!("{took:.1} s")),
            Err(e) => self.say(name, false, &format!("after {took:.1} s: {e}")),
        }
    }

    /// The tests of `programs`, the largest program first.
    fn tests(&self, name: &str, mut programs: Vec<PathBuf>, memory: u64, jobs: usize) {
        programs.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).map_or(0, |m| m.len())));
        for program in programs {
            let Some((folder, short)) = home(&self.root, &program) else {
                self.say(name, false, &format!("{} is of no crate here", program.display()));
                continue;
            };
            let label = format!("{name}-{short}");
            let turn = self.testing.lock().unwrap_or_else(PoisonError::into_inner);
            let shared = self.shared_out(&label, &program, &folder, memory, jobs);
            drop(turn);
            match shared {
                Ok(None) => {}
                Ok(Some(text)) => {
                    self.matched.store(true, Ordering::Relaxed);
                    self.say(name, true, &format!("{short}: {text}"));
                }
                Err(e) => self.say(name, false, &format!("{short}: {e}")),
            }
        }
    }

    /// This program again, as the one that runs the tests: so their processes are watched, and stopped, together.
    fn shared_out(&self, label: &str, program: &Path, folder: &Path, memory: u64, jobs: usize) -> Result<Option<String>, String> {
        let mut command = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        let longest = if self.quick && label.starts_with("core-") { LONG } else { f64::INFINITY };
        command.arg("--share-out").arg(program).arg(folder).arg(self.out.join(label));
        command.arg(jobs.to_string()).arg(longest.to_string()).args(&self.filters);
        let log = self.out.join(format!("{label}.txt"));
        let done = self.room.run(label, &mut command, Some(&log), memory, None)?;
        let text = String::from_utf8_lossy(&std::fs::read(&log).unwrap_or_default()).trim_end().to_owned();
        match done.stopped {
            Some(why) => Err(format!("stopped: {why}")),
            None if done.ok => Ok((!text.is_empty()).then(|| format!("{text}, {} MB at most", done.peak))),
            None => Err(text.replace('\n', "\n         ")),
        }
    }
}

/// The test program a line of `cargo test --no-run` names: `Executable … (target\debug\…\name-0123456789abcdef.exe)`.
fn program(line: &str) -> Option<&str> {
    let line = line.trim_start().strip_prefix("Executable ")?;
    line.rsplit_once('(')?.1.strip_suffix(')')
}

/// The folder of the crate a test program is of, where its tests run, and a short name for it. Cargo builds it in
/// `…/build/<package>/<hash>/out/`.
fn home(root: &Path, program: &Path) -> Option<(PathBuf, String)> {
    let package = program.ancestors().nth(3)?.file_name()?.to_str()?;
    let short = package.strip_prefix("openarchistudio-").unwrap_or(package);
    let folders = [format!("crates/{short}"), format!("apps/{package}"), "crates/object-library".to_owned()];
    let folder = folders.iter().map(|f| root.join(f)).find(|f| f.is_dir())?;
    let stem = program.file_stem()?.to_str()?;
    let kind = stem.rsplit_once('-').map_or(stem, |(name, _)| name).replace("openarchistudio_", "").replace("ui_egui", "lib");
    Some((folder, format!("{short}-{kind}")))
}

fn share_out(args: &[String]) -> Result<bool, String> {
    let [program, folder, out, jobs, longest, filters @ ..] = args else {
        return Err("--share-out PROGRAM FOLDER OUT JOBS LONGEST [FILTER ...]".into());
    };
    let jobs = jobs.parse().map_err(|_| format!("`{jobs}` is no number of processes"))?;
    let longest = longest.parse().map_err(|_| format!("`{longest}` is no number of seconds"))?;
    let report = shards::run(Path::new(program), Path::new(folder), Path::new(out), jobs, longest, filters)?;
    if report.tests > 0 {
        println!("{}", report.text);
    }
    report.bad.iter().for_each(|line| println!("{line}"));
    Ok(report.bad.is_empty())
}

/// Any program under the guard, its output the caller's.
fn within(args: &[String]) -> Result<bool, String> {
    let [memory, program, rest @ ..] = args else { return Err("within MEGABYTES PROGRAM [ARGUMENT ...]".into()) };
    let memory = memory.parse().map_err(|_| format!("`{memory}` is no number of megabytes"))?;
    let mut command = Command::new(program);
    command.args(rest);
    let start = Instant::now();
    let done = Room::default().run(program, &mut command, None, memory, None)?;
    eprintln!("{program}: {:.1} s, {:.0} s of processor time, {} MB at most", start.elapsed().as_secs_f64(), done.cpu, done.peak);
    match done.stopped {
        Some(why) => Err(format!("{program} was stopped: {why}")),
        None => Ok(done.ok),
    }
}

fn verify(args: Vec<String>) -> Result<bool, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().map_err(|e| e.to_string())?;
    // Without Windows' `\\?\`, which some of the tools started here don't take.
    let root = PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
    let out = root.join("target").join("verify");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    // Two independent schedulers would both promise the same free memory, and overwrite each other's logs.
    let lock = std::fs::File::create(out.join("run.lock")).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|e| format!("cannot start a second cargo verify in this checkout: {e}"))?;
    let cpus = std::thread::available_parallelism().map_or(4, usize::from);
    let jobs = cpus.saturating_sub(cpus.div_ceil(4)).max(1);
    let mut run = Run {
        root,
        out,
        room: Room::for_checks(),
        jobs,
        build_jobs: jobs,
        matched: AtomicBool::new(false),
        filters: Vec::new(),
        quick: false,
        bad: Mutex::default(),
        testing: Mutex::default(),
        cores: Mutex::default(),
    };
    if let [cmd, targets @ ..] = args.as_slice()
        && cmd == "build"
    {
        return run.binaries(targets);
    }
    let named = |a: &str| PARTS.iter().find(|(name, _)| *name == a).map(|(_, p)| *p);
    let mut parts: BTreeSet<Part> = args.iter().filter_map(|a| named(a)).collect();
    let all = args.iter().any(|a| a == "all");
    if all {
        parts = PARTS.iter().map(|(_, p)| *p).collect();
    } else if parts.is_empty() {
        parts = changed(&run.root)?;
    }
    if parts.is_empty() {
        println!("nothing changed that a check covers");
        return Ok(true);
    }
    run.filters = args.into_iter().filter(|a| a != "all" && named(a).is_none()).collect();
    run.quick = !all && run.filters.iter().all(|f| f.starts_with('-'));
    // A build and the preceding tests can overlap. Divide the budget instead of giving both the whole machine.
    if parts.iter().map(|&p| builds(p).len().max(usize::from(p == Part::Lint))).sum::<usize>() > 1 {
        run.build_jobs = (jobs / 2).max(1);
    }
    let start = Instant::now();
    std::thread::scope(|scope| {
        for (name, part) in PARTS.into_iter().filter(|(_, p)| parts.contains(p)) {
            let run = &run;
            if part == Part::Fmt {
                scope.spawn(move || run.checked(name, part));
                continue;
            }
            if part == Part::Lint {
                run.checked(name, part);
            }
            for (i, b) in builds(part).iter().enumerate() {
                let programs = run.built(b);
                if programs.is_empty() {
                    continue;
                }
                // What builds beside these tests: the part's next build, or the next part.
                let reserved = match parts.iter().find(|&&p| p > part) {
                    _ if i + 1 < builds(part).len() => run.build_jobs,
                    None => 0,
                    Some(Part::Lint) => run.build_jobs.min(4),
                    Some(_) => run.build_jobs,
                };
                if run.jobs > reserved {
                    scope.spawn(move || run.tests(name, programs, b.tests, run.jobs - reserved));
                } else {
                    run.tests(name, programs, b.tests, 1);
                }
            }
        }
    });
    let cores = run.cores.into_inner().unwrap_or_else(PoisonError::into_inner);
    if cores.contains(&"integration".to_owned()) && cores.contains(&"window".to_owned()) {
        println!(
            "note   the core was built twice, for integration and for window: see \"What keeps a build short\" in crates/verify/CLAUDE.md"
        );
    }
    let bad = run.bad.into_inner().unwrap_or_else(PoisonError::into_inner);
    let bad: Vec<String> = bad.into_iter().collect();
    if bad.is_empty() && !run.matched.load(Ordering::Relaxed) && run.filters.iter().any(|f| !f.starts_with('-')) {
        return Err(format!("no tests matched {}", run.filters.join(" ")));
    }
    let end = if bad.is_empty() { "all passed".to_owned() } else { format!("FAILED: {}", bad.join(", ")) };
    println!("{end} in {:.1} s", start.elapsed().as_secs_f64());
    Ok(bad.is_empty())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("--share-out") => share_out(&args[1..]),
        Some("within") => within(&args[1..]),
        _ => verify(args),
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

    #[test]
    fn a_change_is_checked_by_what_it_can_break() {
        assert_eq!(reached("crates/ui-egui/src/lib.rs"), [Part::Window, Part::Lint]);
        assert_eq!(reached("crates/object-library/src/convert.rs"), [Part::Objects, Part::Integration, Part::Lint]);
        assert!(reached("crates/core/src/model.rs").contains(&Part::Core));
        for path in [
            "crates/test-support/Cargo.toml",
            "crates/test-support/src/lib.rs",
            "crates/core/src/codes/engine_tests.rs",
            "crates/core-tests/tests/engine/tests/sweep.rs",
        ] {
            assert_eq!(reached(path), [Part::Core, Part::Lint]);
        }
        assert!(!reached("crates/core/tests/integration/rename.rs").contains(&Part::Core));
        assert_eq!(reached("crates/core/CLAUDE.md"), [Part::Integration]);
        assert!(reached("samples/house.arch").is_empty() && reached("crates/ui-rune/src/main.rs").is_empty());
    }

    #[test]
    fn a_built_program_is_read_from_cargos_line_and_runs_in_its_crates_folder() {
        let line = r"  Executable unittests src\lib.rs (target\debug\build\openarchistudio-ui-egui\0a\out\openarchistudio_ui_egui-0123456789abcdef.exe)";
        let name = program(line).unwrap();
        assert!(name.starts_with("target") && name.ends_with(".exe"));
        assert_eq!(program("   Compiling openarchistudio-core v0.1.0 (E:\\Projects)"), None);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let at = |package: &str, file: &str| home(&root, &root.join("target/debug/build").join(package).join("0a/out").join(file));
        assert_eq!(
            at("openarchistudio-ui-egui", "openarchistudio_ui_egui-01.exe").unwrap(),
            (root.join("crates/ui-egui"), "ui-egui-lib".into())
        );
        assert_eq!(
            at("openarchistudio-cli", "integration-01.exe").unwrap(),
            (root.join("apps/openarchistudio-cli"), "cli-integration".into())
        );
        assert_eq!(at("openarchistudio-objects", "oas-01.exe").unwrap().0, root.join("crates/object-library"));
    }
}
