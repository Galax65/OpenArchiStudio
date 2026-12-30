//! A test program's tests shared out over several processes, the longest first. Every one of them ends with a result it said itself or is
//! reported: a test that hangs or takes its process down with it has none, and the others still run.
use crate::guard::{Place, Watched};
use crate::load::Load;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Default deadline for one process of tests.
const LIMIT: Duration = Duration::from_secs(1800);
/// The most tests without a result a report names.
const LISTED: usize = 30;
/// What a test is taken to last until it has run once, seconds.
const UNKNOWN: f64 = 1.0;
/// Every command against every hostile value. It takes half of the processes, so it goes first.
const SWEEP: &str = "hostile_params_never_panic_or_break_the_model";

#[derive(Default)]
struct Work {
    /// Shortest first: the longest are taken from the end.
    queue: Vec<String>,
    took: BTreeMap<String, f64>,
    /// How each test ended, and the log that says so.
    ended: BTreeMap<String, (String, PathBuf)>,
    /// What went wrong besides: a process that could not start, or that ended badly though its tests passed.
    wrong: Vec<String>,
    logs: usize,
}

/// What `choice` finds in a program.
pub enum Found {
    Nothing,
    /// Only so many tests too long for this run.
    Long(usize),
    Some(Box<Tests>),
}

/// A process of tests that has ended.
struct Ended {
    text: String,
    ok: bool,
    how: String,
}

/// What of a program's tests to run.
pub struct Choice<'a> {
    /// Those known to take longer than this, seconds, are left out. One that never ended last time runs.
    pub longest: f64,
    pub filters: &'a [String],
}

/// A program's tests, some of them run already.
pub struct Tests {
    /// Its crate's folder, where they run.
    folder: PathBuf,
    /// Their logs. How long each took is kept beside it for next time.
    out: PathBuf,
    /// The program: a copy, since the next build may replace the original during a long run.
    copy: PathBuf,
    names: Vec<String>,
    long: usize,
    longest: f64,
    start: Instant,
    work: Mutex<Work>,
}

pub struct Report {
    pub text: String,
    /// The tests that failed or never ended, with where to read about them.
    pub bad: Vec<String>,
}

/// The tests a runner says have ended, `test path::name ... ok <0.123s>`: the name, how it ended and how long it took. What a
/// test's own child programs print can stand between the dots and the end, lines of it too.
fn results(text: &str) -> Vec<(&str, &str, Option<f64>)> {
    let mut found = Vec::new();
    let mut running = None;
    for line in text.lines() {
        let begun = line.strip_prefix("test ").and_then(|l| l.split_once(" ... "));
        if let Some((name, _)) = begun {
            running = Some(name.strip_suffix(" - should panic").unwrap_or(name));
        }
        let Some(name) = running else { continue };
        let said = begun.map_or(line, |(_, rest)| rest).trim_end();
        let (said, time) = said.rsplit_once(" <").map_or((said, None), |(a, t)| (a, t.strip_suffix("s>").and_then(|t| t.parse().ok())));
        let ended = ["ok", "FAILED"].into_iter().find(|how| said.ends_with(how) && (begun.is_some() || time.is_some()));
        if let Some(how) = ended.or((begun.is_some() && said.starts_with("ignored")).then_some("ignored")) {
            found.push((name, how, time));
            running = None;
        }
    }
    found
}

/// The test that had begun and not ended when `text` stops.
fn running(text: &str) -> Option<&str> {
    let mut begun = text.lines().filter_map(|l| l.strip_prefix("test ")?.split_once(" ... ").map(|(name, _)| name));
    let last = begun.next_back().map(|name| name.strip_suffix(" - should panic").unwrap_or(name))?;
    (!results(text).iter().any(|(name, ..)| *name == last)).then_some(last)
}

/// The tests `program` has whose names hold one of `filters`, all of them for none, but those that hold one after a minus.
pub fn list(program: &Path, folder: &Path, filters: &[String]) -> Result<Vec<String>, String> {
    let (without, with): (Vec<&String>, Vec<&String>) = filters.iter().partition(|f| f.starts_with('-'));
    let left_out = |name: &&str| without.iter().any(|f| name.contains(f.trim_start_matches('-')));
    let out = Command::new(program).arg("--list").args(with).current_dir(folder).output();
    let out = out.map_err(|e| format!("{}: {e}", program.display()))?;
    if !out.status.success() {
        return Err(format!("{} --list: {} {}", program.display(), out.status, String::from_utf8_lossy(&out.stderr)));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.strip_suffix(": test"))
        .filter(|n| !left_out(n))
        .map(str::to_owned)
        .collect())
}

impl Tests {
    /// The tests of `program` that `choice` takes.
    pub fn of(program: &Path, folder: &Path, out: &Path, choice: &Choice) -> Result<Found, String> {
        let said = |e: std::io::Error| format!("{}: {e}", out.display());
        // A filter often selects one program out of sixteen. Leave the other programs and their previous logs alone.
        let mut names = list(program, folder, choice.filters)?;
        let took: BTreeMap<String, f64> =
            std::fs::read_to_string(times(out)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        let listed = names.len();
        names.retain(|n| took.get(n).is_none_or(|&t| t <= choice.longest || t >= LIMIT.as_secs_f64()));
        let long = listed - names.len();
        if names.is_empty() {
            return Ok(if long > 0 { Found::Long(long) } else { Found::Nothing });
        }
        std::fs::create_dir_all(out).map_err(said)?;
        for old in std::fs::read_dir(out).map_err(said)?.flatten() {
            if old.path().extension().is_some_and(|e| e == "log") {
                let _ = std::fs::remove_file(old.path());
            }
        }
        let copy = out.with_extension(if cfg!(windows) { "exe" } else { "bin" });
        std::fs::copy(program, &copy).map_err(said)?;
        let lasts = |name: &String| took.get(name).copied().unwrap_or(UNKNOWN);
        let mut queue = names.clone();
        queue.sort_by(|a, b| a.ends_with(SWEEP).cmp(&b.ends_with(SWEEP)).then_with(|| lasts(a).total_cmp(&lasts(b))));
        let work = Mutex::new(Work { queue, took, ..Work::default() });
        let (folder, out) = (folder.to_owned(), out.to_owned());
        Ok(Found::Some(Box::new(Self { folder, out, copy, names, long, longest: choice.longest, start: Instant::now(), work })))
    }

    /// Whether one of them has `filter` in its name.
    pub fn has(&self, filter: &str) -> bool {
        self.names.iter().any(|n| n.contains(filter))
    }

    fn work(&self) -> MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs what has not run, each process counted in `place` and working on the processors `load` gives it. Where `place` is stopped,
    /// what had not ended is left for another call.
    pub fn run(&self, place: &Place, load: &Load) {
        // Short tests go many to a process and long ones few: a process lasts seconds, and the last ones end together.
        let (left, sum) = {
            let work = self.work();
            (work.queue.len(), work.queue.iter().map(|n| work.took.get(n).copied().unwrap_or(UNKNOWN)).sum::<f64>())
        };
        let aim = (sum / load.most as f64 / 12.0).max(2.0);
        std::thread::scope(|scope| {
            for _ in 0..load.most.min(left) {
                scope.spawn(|| while !place.stopped() && self.batch(place, load, aim) {});
            }
        });
    }

    /// Whether some have not run yet.
    pub fn left(&self) -> bool {
        !self.work().queue.is_empty()
    }

    /// How they went. One that has not run is reported as one that failed.
    pub fn report(&self) -> Report {
        let work = self.work();
        let _ = serde_json::to_string(&work.took).map(|text| std::fs::write(times(&self.out), text));
        let count = |how: &str| work.ended.values().filter(|(said, _)| said == how).count();
        let failed =
            work.ended.iter().filter(|(_, (how, _))| how == "FAILED").map(|(n, (_, log))| format!("FAILED {n}  ({})", log.display()));
        let without: Vec<&String> = self.names.iter().filter(|n| !work.ended.contains_key(*n)).collect();
        let lost = without.iter().take(LISTED).map(|n| format!("NO RESULT {n}"));
        let more = without.len().checked_sub(LISTED + 1).map(|more| format!("NO RESULT of {} more", more + 1));
        let bad: Vec<String> = work.wrong.iter().cloned().chain(failed).chain(lost).chain(more).collect();
        let mut text = format!(
            "{} tests in {:.1} s: {} passed, {} failed or lost, {} ignored",
            self.names.len(),
            self.start.elapsed().as_secs_f64(),
            count("ok"),
            count("FAILED") + without.len(),
            count("ignored")
        );
        if self.long > 0 {
            text += &format!(", {} longer than {} s left to `cargo verify all`", self.long, self.longest);
        }
        Report { text, bad }
    }

    /// The next tests to run, together, in a process of their own; none left, false.
    fn batch(&self, place: &Place, load: &Load, aim: f64) -> bool {
        let (names, log, wide) = {
            let mut w = self.work();
            let (mut names, mut size) = (Vec::new(), 0.0);
            let wide = w.queue.last().map_or(1, |first| workers(first, load.most));
            while names.len() < 150
                && let Some(next) = w.queue.pop()
            {
                let lasts = w.took.get(&next).copied().unwrap_or(UNKNOWN);
                if !names.is_empty() && (wide > 1 || workers(&next, load.most) > 1 || size + lasts > aim) {
                    w.queue.push(next);
                    break;
                }
                size += lasts;
                names.push(next);
            }
            w.logs += 1;
            (names, self.out.join(format!("{}.log", w.logs)), wide)
        };
        if names.is_empty() {
            return false;
        }
        let share = match load.take(wide) {
            Ok(share) if !place.stopped() => share,
            other => {
                let mut w = self.work();
                w.queue.extend(names);
                w.wrong.extend(other.err());
                return false;
            }
        };
        let ended = process(&names, &log, &self.copy, &self.folder, share.threads(), place);
        drop(share);
        self.take_in(names, ended, &log, place.stopped())
    }

    /// Writes down how a process that ran `names` ended; whether to go on.
    fn take_in(&self, names: Vec<String>, ended: std::io::Result<Ended>, log: &Path, stopped: bool) -> bool {
        let mut w = self.work();
        let ended = match ended {
            Ok(ended) => ended,
            Err(e) => {
                w.wrong.push(format!("no process of tests: {e}  ({})", log.display()));
                w.queue.extend(names);
                return false;
            }
        };
        let (mut some, mut failed) = (false, false);
        for (name, how, time) in results(&ended.text) {
            if names.iter().any(|n| n == name) {
                (some, failed) = (true, failed || how == "FAILED");
                w.ended.insert(name.to_owned(), (how.to_owned(), log.to_owned()));
                // A failure's time could take the test for a long one and leave it out next time.
                w.took.extend(time.filter(|_| how == "ok").map(|t| (name.to_owned(), t)));
            }
        }
        let mut left: Vec<String> = names.into_iter().filter(|n| !w.ended.contains_key(n)).collect();
        if stopped {
            w.queue.extend(left);
            return true;
        }
        if left.is_empty() {
            if !ended.ok && !failed {
                w.wrong.push(format!("a process of tests ended with {}, though each of them passed  ({})", ended.how, log.display()));
            }
            return true;
        }
        // The one that was running took the process with it, or went on too long: it goes first next time, alone. The others have not run.
        if let Some(at) = running(&ended.text).and_then(|name| left.iter().position(|n| n == name)) {
            let name = left.swap_remove(at);
            w.wrong.push(format!("{name} took its process with it, {}  ({})", ended.how, log.display()));
            w.took.insert(name, LIMIT.as_secs_f64());
            some = true;
        }
        if some {
            w.queue.extend(left);
        } else {
            w.wrong.push(format!("a process of tests ended with {} before any of them  ({})", ended.how, log.display()));
        }
        true
    }
}

impl Drop for Tests {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.copy);
    }
}

fn times(out: &Path) -> PathBuf {
    out.with_extension("times.json")
}

/// Some tests distribute their own cases. Charge their workers against the same budget as single-threaded tests.
fn workers(name: &str, jobs: usize) -> usize {
    if name.ends_with(SWEEP) || matches!(name, "property::changes" | "property::nochange") {
        jobs.div_ceil(2)
    } else if name.contains("every_plan_finds_from_the_lookup") || name.contains("::random_edits_draw_a_plan") {
        jobs.min(6)
    } else if name.contains("whatever_a_command_is_given_a_session") || name.contains("::random_edits_bring_a_section") {
        jobs.min(4)
    } else if name.contains("::random_edits_of_the_other_kinds_check_sync") {
        jobs.min(3)
    } else if name.starts_with("view3d_update_tests::random_edits_") {
        jobs.min(2)
    } else {
        1
    }
}

fn process(names: &[String], log: &Path, program: &Path, folder: &Path, threads: usize, place: &Place) -> std::io::Result<Ended> {
    let out = std::fs::File::create(log)?;
    let campaign = std::env::var("P_THREADS").ok().and_then(|n| n.parse::<usize>().ok()).unwrap_or(threads).clamp(1, threads);
    let mut child = Command::new(program)
        .args(["-Zunstable-options", "--report-time", "--test-threads", "1", "--exact"])
        .args(names)
        .env("RAYON_NUM_THREADS", threads.to_string())
        .env("P_THREADS", campaign.to_string())
        // Only a nightly runner says how long a test took, unless told it may.
        .env("RUSTC_BOOTSTRAP", "1")
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .spawn()?;
    place.add(child.id());
    let start = Instant::now();
    let mut watched = Watched::default();
    let pause = Duration::from_millis(20);
    // This one test drives every command with the entire input corpus.
    // With only one or two workers the complete sweep can exceed the
    // ordinary batch deadline even on an otherwise idle machine.
    let limit = if threads <= 2 && names.iter().any(|name| name.ends_with(SWEEP)) { LIMIT * 3 } else { LIMIT };
    let (status, late) = loop {
        if let Some(status) = child.try_wait()? {
            break (status, false);
        }
        // One started while the others were being stopped is not among them yet.
        let late = start.elapsed() > limit;
        if late || place.stopped() || place.blind(&mut watched, pause) {
            place.end(child.id());
            // It may have ended by now.
            let _ = child.kill();
            break (child.wait()?, late);
        }
        std::thread::sleep(pause);
    };
    place.remove(child.id());
    let how = if late { format!("stopped after {} minutes", limit.as_secs() / 60) } else { status.to_string() };
    Ok(Ended { text: String::from_utf8_lossy(&std::fs::read(log)?).into_owned(), ok: status.success(), how })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::Room;

    #[test]
    fn a_result_is_read_however_the_test_ended() {
        let one = |line| results(line).first().copied();
        assert_eq!(one("test a::b ... ok <0.250s>"), Some(("a::b", "ok", Some(0.25))));
        assert_eq!(one("test a::b ... FAILED <12.000s>"), Some(("a::b", "FAILED", Some(12.0))));
        assert_eq!(one("test a::b ... ignored, needs a card"), Some(("a::b", "ignored", None)));
        assert_eq!(one("test a::b - should panic ... ok <0.001s>"), Some(("a::b", "ok", Some(0.001))));
        assert_eq!(one("test a::b ... a child said this ok"), Some(("a::b", "ok", None)));
        assert_eq!(one("test result: ok. 3 passed; 0 failed"), None);
        assert_eq!(one("running 3 tests"), None);
        let child = "test a::b ... \nrunning 1 test\nok <3.216s>\ntest a::c ... ok <2.000s>\ntest a::hangs ... \nrunning 1 test";
        assert_eq!(results(child), [("a::b", "ok", Some(3.216)), ("a::c", "ok", Some(2.0))]);
    }

    #[test]
    fn this_programs_own_tests_are_listed_and_shared_out() {
        const LONG: &str = "shards::tests::a_result_is_read_however_the_test_ended";
        let program = std::env::current_exe().unwrap();
        let out = tempfile::tempdir().unwrap();
        let filter = ["a_result_is".to_owned()];
        assert_eq!(list(&program, Path::new("."), &filter).unwrap(), [LONG]);
        let out_of_it = [filter[0].clone(), "-however".to_owned()];
        assert!(list(&program, Path::new("."), &out_of_it).unwrap().is_empty(), "a word after a minus leaves out");
        let own = out.path().join("own");
        let (load, room) = (Load::new(4).unwrap(), Room::new(None));
        let run = |longest| match Tests::of(&program, Path::new("."), &own, &Choice { longest, filters: &filter }).unwrap() {
            Found::Some(tests) => {
                tests.run(&room.enter("own", 2000, 100, false).unwrap(), &load);
                Some(tests.report())
            }
            Found::Long(1) => None,
            _ => panic!("the test was not found"),
        };
        let report = run(60.0).unwrap();
        assert!(report.bad.is_empty() && report.text.contains(": 1 passed, 0 failed"), "{} {:?}", report.text, report.bad);
        let times = out.path().join("own.times.json");
        assert!(times.exists(), "how long it took is kept");
        let lasted = |seconds: f64| std::fs::write(&times, serde_json::to_string(&BTreeMap::from([(LONG, seconds)])).unwrap()).unwrap();
        lasted(61.0);
        assert!(run(60.0).is_none(), "a long test is left out");
        assert!(run(f64::INFINITY).is_some(), "unless every test is asked for");
        lasted(LIMIT.as_secs_f64());
        assert!(run(60.0).is_some(), "one that never ended is not taken for a long one");
    }

    /// What the tests below do when this program is run as `faulty` by the last one; under its own name, nothing.
    fn faulty() -> bool {
        std::env::current_exe().is_ok_and(|e| e.file_stem().is_some_and(|n| n == "faulty"))
    }

    #[test]
    fn fault_a_passes() {}

    #[test]
    fn fault_b_ends_the_process_as_if_all_were_well() {
        if faulty() {
            std::process::exit(0);
        }
    }

    #[test]
    fn fault_c_crashes() {
        if faulty() {
            std::process::abort();
        }
    }

    #[test]
    fn fault_d_fails() {
        assert!(!faulty());
    }

    #[test]
    fn fault_e_passes_after_the_others() {}

    #[test]
    fn every_test_has_a_result_or_the_run_fails() {
        let program = std::env::current_exe().unwrap();
        let out = tempfile::tempdir().unwrap();
        let room = Room::new(None);
        let of = |filters: &[&str]| {
            let filters: Vec<String> = filters.iter().map(|f| (*f).to_owned()).collect();
            match Tests::of(&program, Path::new("."), &out.path().join("faulty"), &Choice { longest: 60.0, filters: &filters }).unwrap() {
                Found::Some(tests) => tests,
                _ => panic!("no tests"),
            }
        };
        let place = room.enter("faulty", 2000, 100, false).unwrap();

        // Five in one process, one of which ends it, one crashes it and one fails: the two that pass still do.
        let tests = of(&["fault_a", "fault_b", "fault_c", "fault_d", "fault_e"]);
        tests.run(&place, &Load::new(1).unwrap());
        let report = tests.report();
        assert!(!tests.left() && report.text.contains(": 2 passed, 3 failed or lost"), "{}", report.text);
        for (name, said) in [("fault_b", "NO RESULT"), ("fault_c", "NO RESULT"), ("fault_d", "FAILED")] {
            assert!(report.bad.iter().any(|b| b.starts_with(said) && b.contains(name)), "{name}: {:?}", report.bad);
        }
        assert_eq!(report.bad.iter().filter(|b| b.contains("took its process with it")).count(), 2, "{:?}", report.bad);

        // No processor to be had: nothing ran, and that is no success.
        let load = Load::new(4).unwrap();
        load.broken.store(true, std::sync::atomic::Ordering::Relaxed);
        let tests = of(&["fault_a", "fault_e"]);
        tests.run(&place, &load);
        let report = tests.report();
        assert!(tests.left() && report.text.contains(": 0 passed, 2 failed or lost"), "{}", report.text);
        assert!(report.bad.iter().any(|b| b.contains("broken by a test")), "{:?}", report.bad);

        // No program to run.
        let tests = of(&["fault_a"]);
        std::fs::remove_file(&tests.copy).unwrap();
        tests.run(&place, &Load::new(4).unwrap());
        let report = tests.report();
        assert!(report.bad.iter().any(|b| b.contains("no process of tests")) && report.bad.len() == 2, "{:?}", report.bad);

        // What was stopped waits for another run.
        let tests = of(&["fault_a", "fault_e"]);
        let ended = || {
            Ok(Ended { text: "test shards::tests::fault_a_passes ... ok <0.001s>\n".to_owned(), ok: false, how: "exit code: 1".to_owned() })
        };
        assert!(tests.take_in(tests.names.clone(), ended(), Path::new("log"), true) && tests.left());
        assert!(tests.report().bad.iter().any(|b| b.contains("NO RESULT") && b.contains("fault_e")));

        // All passed, and the process says otherwise.
        let tests = of(&["fault_a"]);
        tests.work().queue.clear();
        assert!(tests.take_in(tests.names.clone(), ended(), Path::new("log"), false));
        assert!(tests.report().bad[0].contains("though each of them passed"), "{:?}", tests.report().bad);
    }

    #[test]
    fn the_test_that_was_running_is_told_from_the_text() {
        assert_eq!(running("test a::b ... ok <0.1s>\ntest a::c ... "), Some("a::c"));
        assert_eq!(running("test a::b ... \nrunning 1 test\n"), Some("a::b"));
        assert_eq!(running("test a::b ... ok <0.1s>\n\ntest result: ok."), None);
    }
}
