//! `cargo verify`: the checks of a change, as fast as this machine does them without running out of memory.
//!
//! ```text
//! cargo verify                    what the files changed since the last commit can break
//! cargo verify all                everything a commit needs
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
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

const CORE: &str = "openarchistudio-core";
/// Every command against every hostile value, minutes of every processor: run by `cargo verify all` and by its name.
const SWEEP: &str = "hostile_params_never_panic_or_break_the_model";
const SETTINGS: [&str; 5] = ["--locked", "--config", "ci/fast-build.toml", "--config", "ci/local-tests.toml"];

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
    /// What Cargo is asked for. All but the translator's and the core's own tests select the whole workspace: Cargo gives each
    /// selection of packages its own features, and so its own build of the core.
    select: &'static [&'static str],
    /// The most memory the build takes, MB.
    memory: u64,
    /// The most memory its tests take together, MB.
    tests: u64,
}

fn build(part: Part) -> Option<Build> {
    Some(match part {
        Part::Objects => Build { select: &["-p", "openarchistudio-objects"], memory: 5000, tests: 3000 },
        Part::Integration => Build { select: &["--workspace", "--test", "*"], memory: 11500, tests: 2500 },
        Part::Window => Build { select: &["--workspace", "--exclude", CORE, "--lib", "--bins"], memory: 11500, tests: 7500 },
        Part::Core => Build { select: &["-p", CORE, "--lib"], memory: 12500, tests: 7500 },
        Part::Fmt | Part::Lint => return None,
    })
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
    if within(&["crates/object-library/"]) {
        return &[Objects, Integration, Lint];
    }
    if within(&["crates/core/tests/", "apps/openarchistudio-cli/"]) {
        return &[Integration, Lint];
    }
    if within(&["crates/ui-egui/", "translations/ui/", "apps/openarchistudio/"]) {
        return &[Window, Lint];
    }
    if within(&["crates/core/", "crates/oas/", "crates/i18n/", "translations/", "data/", "assets/", "Cargo.", "ci/", "clippy.toml"]) {
        return &[Objects, Integration, Window, Core, Lint];
    }
    if within(&["crates/"]) {
        return &[Integration, Window, Lint];
    }
    &[]
}

fn changed(root: &Path) -> Result<BTreeSet<Part>, String> {
    let out = Command::new("git").args(["status", "--porcelain", "-uall"]).current_dir(root).output().map_err(|e| format!("git: {e}"))?;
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
    filters: Vec<String>,
    bad: Mutex<BTreeSet<String>>,
    /// Held by the program whose tests run: each uses every processor, and two at once would slow each other's timed tests.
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
    fn say(&self, name: &str, ok: bool, text: &str) {
        println!("{} {name}: {text}", if ok { "ok    " } else { "FAILED" });
        if !ok {
            self.bad.lock().unwrap_or_else(PoisonError::into_inner).insert(name.to_owned());
        }
    }

    /// Cargo's `command` with `args`, in at most `memory` MB: what it printed and the most it held, or what went wrong. It is
    /// tried with the first of `threads`, and with the next where that took more memory.
    fn cargo(&self, name: &str, memory: u64, threads: &[usize], command: &str, args: &[&str]) -> Result<(String, u64), String> {
        let log = self.out.join(format!("{name}.txt"));
        let mut left = threads.iter();
        loop {
            let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
            cargo.arg(command).current_dir(&self.root).env("CARGO_INCREMENTAL", "1");
            if let Some(n) = left.next() {
                cargo.args(["-j", &n.min(&self.jobs).to_string()]);
            }
            let done = self.room.run(name, cargo.args(args), Some(&log), memory, None)?;
            let text = String::from_utf8_lossy(&std::fs::read(&log).unwrap_or_default()).into_owned();
            match done.stopped {
                Some(why) if left.len() > 0 => println!("       {name} was stopped: {why}; again with fewer threads"),
                Some(why) => return Err(format!("stopped: {why}; close other programs or try again: what was built is kept")),
                None if done.ok => return Ok((text, done.peak)),
                None => return Err(wrong(&text)),
            }
        }
    }

    fn part(&self, name: &str, part: Part) -> Vec<PathBuf> {
        let start = Instant::now();
        let took = || format!("{:.0} s", start.elapsed().as_secs_f64());
        let mut peak = 0;
        let result = match (part, build(part)) {
            (_, Some(b)) => {
                let mut args = vec!["--no-run", "--message-format=short"];
                args.extend(SETTINGS.iter().chain(b.select));
                self.cargo(name, b.memory, &[16, 6], "test", &args).map(|(text, most)| {
                    peak = most;
                    if text.contains("Compiling openarchistudio-core ") {
                        self.cores.lock().unwrap_or_else(PoisonError::into_inner).push(name.to_owned());
                    }
                    text.lines().filter_map(program).map(|p| self.root.join(p)).collect()
                })
            }
            (Part::Fmt, _) => self.cargo(name, 500, &[], "fmt", &["--check"]).map(|_| Vec::new()).map_err(|_| "run cargo fmt".to_owned()),
            _ => {
                // The core with its tests takes most, so it goes last and alone. The other targets are what the tests build, and
                // the plain libraries aren't: they have the features no test asks for.
                let lint = |select: &[&str], threads: usize| {
                    let start = ["--message-format=short", "--keep-going", "--workspace", "--all-targets"];
                    self.cargo(name, 9000, &[threads, 1], "clippy", &[&start, &SETTINGS[..], select, &["--", "-D", "warnings"]].concat())
                };
                lint(&["--exclude", CORE], 4).and_then(|_| lint(&[], 2)).map(|_| Vec::new())
            }
        };
        match result {
            Ok(programs) if programs.is_empty() => self.say(name, true, &took()),
            Ok(programs) => {
                println!("       {name} built in {}, {peak} MB at most", took());
                return programs;
            }
            Err(e) => self.say(name, false, &format!("after {}: {e}", took())),
        }
        Vec::new()
    }

    /// The tests of `programs`, the largest program first.
    fn tests(&self, name: &str, mut programs: Vec<PathBuf>, memory: u64) {
        programs.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).map_or(0, |m| m.len())));
        for program in programs {
            let Some((folder, short)) = home(&self.root, &program) else {
                self.say(name, false, &format!("{} is of no crate here", program.display()));
                continue;
            };
            let label = format!("{name}-{short}");
            // A copy, so the next build may replace the program while its tests run.
            let copy = self.out.join(format!("{label}.exe"));
            let turn = self.testing.lock().unwrap_or_else(PoisonError::into_inner);
            let shared =
                std::fs::copy(&program, &copy).map_err(|e| e.to_string()).and_then(|_| self.shared_out(&label, &copy, &folder, memory));
            drop(turn);
            let _ = std::fs::remove_file(&copy);
            match shared {
                Ok(text) if text.starts_with("0 tests") => {}
                Ok(text) => self.say(name, true, &format!("{short}: {text}")),
                Err(e) => self.say(name, false, &format!("{short}: {e}")),
            }
        }
    }

    /// This program again, as the one that runs the tests: so their processes are watched, and stopped, together.
    fn shared_out(&self, label: &str, copy: &Path, folder: &Path, memory: u64) -> Result<String, String> {
        let mut command = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        command.arg("--share-out").arg(copy).arg(folder).arg(self.out.join(label)).arg(self.jobs.to_string()).args(&self.filters);
        let log = self.out.join(format!("{label}.txt"));
        let done = self.room.run(label, &mut command, Some(&log), memory, None)?;
        let text = String::from_utf8_lossy(&std::fs::read(&log).unwrap_or_default()).trim_end().to_owned();
        match done.stopped {
            Some(why) => Err(format!("stopped: {why}")),
            None if done.ok => Ok(format!("{text}, {} MB at most", done.peak)),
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
    let [program, folder, out, jobs, filters @ ..] = args else { return Err("--share-out PROGRAM FOLDER OUT JOBS [FILTER ...]".into()) };
    let jobs = jobs.parse().map_err(|_| format!("`{jobs}` is no number of processes"))?;
    let report = shards::run(Path::new(program), Path::new(folder), Path::new(out), jobs, filters)?;
    println!("{}", report.text);
    report.bad.iter().for_each(|line| println!("{line}"));
    Ok(report.bad.is_empty() && report.tests < usize::MAX)
}

/// Any program under the guard, its output the caller's.
fn within(args: &[String]) -> Result<bool, String> {
    let [memory, program, rest @ ..] = args else { return Err("within MEGABYTES PROGRAM [ARGUMENT ...]".into()) };
    let memory = memory.parse().map_err(|_| format!("`{memory}` is no number of megabytes"))?;
    let mut command = Command::new(program);
    command.args(rest);
    let done = Room::default().run(program, &mut command, None, memory, None)?;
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
    let named = |a: &str| PARTS.iter().find(|(name, _)| *name == a).map(|(_, p)| *p);
    let mut parts: BTreeSet<Part> = args.iter().filter_map(|a| named(a)).collect();
    let all = args.iter().any(|a| a == "all");
    if all {
        parts = PARTS.iter().map(|(_, p)| *p).collect();
    } else if parts.is_empty() {
        parts = changed(&root)?;
    }
    if parts.is_empty() {
        println!("nothing changed that a check covers");
        return Ok(true);
    }
    let mut filters: Vec<String> = args.into_iter().filter(|a| a != "all" && named(a).is_none()).collect();
    if !all && parts.contains(&Part::Core) && filters.iter().all(|f| f.starts_with('-')) {
        filters.push(format!("-{SWEEP}"));
        println!("       without the sweep of hostile values, which `cargo verify all` runs");
    }
    let jobs = std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(5).max(2));
    let run =
        Run { root, out, room: Room::default(), jobs, filters, bad: Mutex::default(), testing: Mutex::default(), cores: Mutex::default() };
    let start = Instant::now();
    std::thread::scope(|scope| {
        for (name, part) in PARTS.into_iter().filter(|(_, p)| parts.contains(p)) {
            let run = &run;
            if part == Part::Fmt {
                scope.spawn(move || run.part(name, part));
                continue;
            }
            let programs = run.part(name, part);
            if let Some(b) = build(part).filter(|_| !programs.is_empty()) {
                scope.spawn(move || run.tests(name, programs, b.tests));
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
    let end = if bad.is_empty() { "all passed".to_owned() } else { format!("FAILED: {}", bad.join(", ")) };
    println!("{end} in {:.0} s", start.elapsed().as_secs_f64());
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
