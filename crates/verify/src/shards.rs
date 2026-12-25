//! A test program's tests shared out over several processes, the longest first. A test that hangs or takes its process down with
//! it is reported as one without a result, and the others still run.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// No process of tests runs longer than this: one that does hangs.
const LIMIT: Duration = Duration::from_secs(1800);
/// What a test is taken to last until it has run once, seconds.
const UNKNOWN: f64 = 1.0;

#[derive(Default)]
struct Work {
    /// Shortest first: the longest are taken from the end.
    queue: Vec<String>,
    took: BTreeMap<String, f64>,
    /// How each test ended, and the log that says so.
    ended: BTreeMap<String, (String, PathBuf)>,
    logs: usize,
}

pub struct Report {
    pub tests: usize,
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

/// The tests `program` has whose names hold one of `filters`, all of them for none, but those that hold one after a minus.
pub fn list(program: &Path, folder: &Path, filters: &[String]) -> Result<Vec<String>, String> {
    let (without, with): (Vec<&String>, Vec<&String>) = filters.iter().partition(|f| f.starts_with('-'));
    let left_out = |name: &&str| without.iter().any(|f| name.contains(f.trim_start_matches('-')));
    let out = Command::new(program).arg("--list").args(with).current_dir(folder).stderr(Stdio::null()).output();
    let out = out.map_err(|e| format!("{}: {e}", program.display()))?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.strip_suffix(": test"))
        .filter(|n| !left_out(n))
        .map(str::to_owned)
        .collect())
}

/// Runs the tests of `program` in `jobs` processes, their logs in `out`. How long each took is kept beside `out` for next time.
pub fn run(program: &Path, folder: &Path, out: &Path, jobs: usize, filters: &[String]) -> Result<Report, String> {
    let said = |e: std::io::Error| format!("{}: {e}", out.display());
    std::fs::create_dir_all(out).map_err(said)?;
    for old in std::fs::read_dir(out).map_err(said)?.flatten() {
        if old.path().extension().is_some_and(|e| e == "log") {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let times = out.with_extension("times.json");
    let took: BTreeMap<String, f64> =
        std::fs::read_to_string(&times).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    let names = list(program, folder, filters)?;
    let lasts = |name: &String| took.get(name).copied().unwrap_or(UNKNOWN);
    let mut queue = names.clone();
    queue.sort_by(|a, b| lasts(a).total_cmp(&lasts(b)));
    // Short tests go many to a process and long ones few: a process lasts seconds, and the last ones end together.
    let aim = (names.iter().map(lasts).sum::<f64>() / jobs.max(1) as f64 / 12.0).max(2.0);
    let work = Mutex::new(Work { queue, took, ..Work::default() });
    let start = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..jobs.max(1) {
            scope.spawn(|| while batch(&work, aim, program, folder, out) {});
        }
    });
    let work = work.into_inner().unwrap_or_else(PoisonError::into_inner);
    let _ = serde_json::to_string(&work.took).map(|text| std::fs::write(&times, text));
    let count = |how: &str| work.ended.values().filter(|(said, _)| said == how).count();
    let failed = work.ended.iter().filter(|(_, (how, _))| how == "FAILED").map(|(n, (_, log))| format!("FAILED {n}  ({})", log.display()));
    let lost = names.iter().filter(|n| !work.ended.contains_key(*n)).map(|n| format!("NO RESULT {n}"));
    let bad: Vec<String> = failed.chain(lost).collect();
    let text = format!(
        "{} tests in {:.0} s: {} passed, {} failed or lost, {} ignored",
        names.len(),
        start.elapsed().as_secs_f64(),
        count("ok"),
        bad.len(),
        count("ignored")
    );
    Ok(Report { tests: names.len(), text, bad })
}

/// The next tests to run, together, in a process of their own; none left, false.
fn batch(work: &Mutex<Work>, aim: f64, program: &Path, folder: &Path, out: &Path) -> bool {
    let (names, log) = {
        let mut w = work.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut names, mut size) = (Vec::new(), 0.0);
        while names.len() < 150
            && let Some(next) = w.queue.pop()
        {
            let lasts = w.took.get(&next).copied().unwrap_or(UNKNOWN);
            if !names.is_empty() && size + lasts > aim {
                w.queue.push(next);
                break;
            }
            size += lasts;
            names.push(next);
        }
        w.logs += 1;
        (names, out.join(format!("{}.log", w.logs)))
    };
    if names.is_empty() {
        return false;
    }
    let text = process(&names, &log, program, folder).unwrap_or_default();
    let mut w = work.lock().unwrap_or_else(PoisonError::into_inner);
    for (name, how, time) in results(&text) {
        if names.iter().any(|n| n == name) {
            w.ended.insert(name.to_owned(), (how.to_owned(), log.clone()));
            w.took.extend(time.map(|t| (name.to_owned(), t)));
        }
    }
    // The first that never ended goes first next time, alone.
    if let Some(name) = names.iter().find(|n| !w.ended.contains_key(*n)).cloned() {
        w.took.insert(name, LIMIT.as_secs_f64());
    }
    true
}

fn process(names: &[String], log: &Path, program: &Path, folder: &Path) -> std::io::Result<String> {
    let out = std::fs::File::create(log)?;
    let mut child = Command::new(program)
        .args(["-Zunstable-options", "--report-time", "--test-threads", "1", "--exact"])
        .args(names)
        // Only a nightly runner says how long a test took, unless told it may.
        .env("RUSTC_BOOTSTRAP", "1")
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .spawn()?;
    let start = Instant::now();
    while child.try_wait()?.is_none() {
        if start.elapsed() > LIMIT {
            child.kill()?;
            child.wait()?;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(String::from_utf8_lossy(&std::fs::read(log)?).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let program = std::env::current_exe().unwrap();
        let out = tempfile::tempdir().unwrap();
        let filter = ["a_result_is".to_owned()];
        assert_eq!(list(&program, Path::new("."), &filter).unwrap(), ["shards::tests::a_result_is_read_however_the_test_ended"]);
        let out_of_it = [filter[0].clone(), "-however".to_owned()];
        assert!(list(&program, Path::new("."), &out_of_it).unwrap().is_empty(), "a word after a minus leaves out");
        let report = run(&program, Path::new("."), &out.path().join("own"), 4, &filter).unwrap();
        assert!(report.bad.is_empty() && report.tests == 1, "{} {:?}", report.text, report.bad);
        assert!(out.path().join("own.times.json").exists(), "how long it took is kept");
    }
}
