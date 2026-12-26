//! Programs run under a memory limit: a build or a test run that would take the memory the user's own programs need is stopped,
//! and starts only once there is room for it.
use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// What is always left to the rest of the machine, MB.
pub const RESERVE: u64 = 3000;
const TICK: Duration = Duration::from_millis(200);

/// The machine's memory as the programs running share it.
#[derive(Clone, Default)]
pub struct Room {
    shared: Arc<Jobs>,
    /// A check running alone may start with this much free above the reserve. None requires the entire limit.
    minimum: Option<u64>,
}

#[derive(Default)]
struct Jobs {
    /// What each program running may take, and what it holds now, MB.
    held: Mutex<Vec<(u64, u64)>>,
    left: Condvar,
}

pub struct Done {
    pub ok: bool,
    /// Why it was stopped, where it was.
    pub stopped: Option<String>,
    pub peak: u64,
    /// The processor time it and all it started took, seconds, as last sampled.
    pub cpu: f64,
}

fn mb(bytes: u64) -> u64 {
    bytes >> 20
}

fn system() -> std::io::Result<System> {
    let mut system = System::new().map_err(|e| std::io::Error::other(format!("the machine's memory can't be read: {e}")))?;
    system.refresh_memory();
    Ok(system)
}

/// The program `root` and everything it started, by what each says its parent is.
fn tree(system: &System, root: Pid) -> Vec<Pid> {
    let mut found = vec![root];
    let mut from = 0;
    while from < found.len() {
        let parent = found[from];
        from += 1;
        let children = system.processes().iter().filter(|(pid, p)| p.parent() == Some(parent) && !found.contains(pid)).map(|(pid, _)| *pid);
        let children: Vec<Pid> = children.collect();
        found.extend(children);
    }
    found
}

impl Room {
    /// A warm build may need only 100 MB. Let a check start alone with less than its full reservation, and enforce the
    /// system reserve throughout the run. `within` still waits for the full amount the caller asked for.
    pub fn for_checks() -> Self {
        Self { shared: Arc::default(), minimum: Some(4096) }
    }

    /// Keep accounting for the same running jobs while raising the starting threshold on larger workstations.
    pub fn starting_at(&self, mb: u64) -> Self {
        Self { shared: self.shared.clone(), minimum: Some(mb) }
    }

    pub fn available(&self) -> Result<u64, String> {
        Ok(mb(system().map_err(|e| e.to_string())?.available_memory()).saturating_sub(RESERVE))
    }

    /// Waits until `most` MB fit beside what the other programs may still take, and keeps them.
    fn enter(&self, what: &str, most: u64) -> std::io::Result<()> {
        let Jobs { held, left } = &*self.shared;
        let mut jobs = held.lock().unwrap_or_else(PoisonError::into_inner);
        let mut told = false;
        loop {
            let owed: u64 = jobs.iter().map(|(cap, used)| cap.saturating_sub(*used)).sum();
            let system = system()?;
            let room = mb(system.available_memory()).saturating_sub(owed + RESERVE);
            let mut required = most;
            if jobs.is_empty()
                && let Some(minimum) = self.minimum
            {
                required = most.min(minimum.min((mb(system.total_memory()) / 3).max(4096)));
            }
            if room >= required {
                jobs.push((most, 0));
                return Ok(());
            }
            if !told {
                println!("       {what} waits: it needs {required} MB to start and there is room for {room}");
                told = true;
            }
            jobs = left.wait_timeout(jobs, Duration::from_secs(2)).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn change(&self, most: u64, was: u64, now: Option<u64>) {
        let Jobs { held, left } = &*self.shared;
        let mut jobs = held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(i) = jobs.iter().position(|j| *j == (most, was)) {
            match now {
                Some(now) => jobs[i].1 = now,
                None => {
                    jobs.swap_remove(i);
                }
            }
        }
        if now.is_none() {
            left.notify_all();
        }
    }

    /// Runs `command` with its output in `log`, or as this program's own, and stops it with all it started when they hold more than `most` MB together,
    /// or the machine runs short, or `until` passes.
    pub fn run(&self, what: &str, command: &mut Command, log: Option<&Path>, most: u64, until: Option<Duration>) -> Result<Done, String> {
        self.enter(what, most).map_err(|e| format!("{what}: {e}"))?;
        let mut used = 0;
        let done = self.watch(command, log, most, until, &mut used);
        self.change(most, used, None);
        done.map_err(|e| format!("{what}: {e}"))
    }

    fn watch(
        &self,
        command: &mut Command,
        log: Option<&Path>,
        most: u64,
        until: Option<Duration>,
        used: &mut u64,
    ) -> std::io::Result<Done> {
        if let Some(log) = log {
            let out = File::create(log)?;
            command.stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out);
        }
        let (start, mut system, mut peak) = (Instant::now(), system()?, 0);
        let mut spent: HashMap<Pid, u64> = HashMap::new();
        let cpu = |spent: &HashMap<Pid, u64>| spent.values().sum::<u64>() as f64 / 1000.0;
        let mut child = command.spawn()?;
        let root = Pid::from_u32(child.id());
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Done { ok: status.success(), stopped: None, peak, cpu: cpu(&spent) });
            }
            system.refresh_memory();
            system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_memory().with_cpu());
            let family = tree(&system, root);
            let now = mb(family.iter().filter_map(|pid| system.process(*pid)).map(sysinfo::Process::memory).sum());
            spent.extend(family.iter().filter_map(|pid| Some((*pid, system.process(*pid)?.accumulated_cpu_time()))));
            self.change(most, *used, Some(now));
            *used = now;
            peak = peak.max(now);
            let left = mb(system.available_memory());
            let why = if now > most {
                format!("it took {now} MB of the {most} it may")
            } else if left < RESERVE {
                format!("the machine had {left} MB left")
            } else if until.is_some_and(|t| start.elapsed() > t) {
                "it took too long".to_owned()
            } else {
                // A filtered test executable often exits in milliseconds. Reap it promptly without scanning the entire
                // process table more often, and keep the same sampling interval for long builds.
                let sampled = Instant::now();
                let mut pause = Duration::from_millis(8);
                while let Some(left) = TICK.checked_sub(sampled.elapsed()) {
                    std::thread::sleep(pause.min(left));
                    if let Some(status) = child.try_wait()? {
                        return Ok(Done { ok: status.success(), stopped: None, peak, cpu: cpu(&spent) });
                    }
                    pause *= 2;
                }
                continue;
            };
            stop(&mut child, &system, &family)?;
            return Ok(Done { ok: false, stopped: Some(why), peak, cpu: cpu(&spent) });
        }
    }
}

fn stop(child: &mut Child, system: &System, family: &[Pid]) -> std::io::Result<()> {
    // Its own first, so that it starts nothing more.
    let _ = child.kill();
    for pid in family {
        if let Some(p) = system.process(*pid) {
            p.kill();
        }
    }
    child.wait().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This program run again for one of the tests below, which only then does anything.
    fn again(test: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", test, "--ignored", "--nocapture"]);
        command
    }

    #[test]
    #[ignore = "run by the tests below as a program that takes memory"]
    fn hungry() {
        let mut held = Vec::new();
        for _ in 0..60 {
            held.push(vec![1u8; 10 << 20]);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(held.len(), 60);
    }

    #[test]
    fn a_program_that_takes_more_than_it_may_is_stopped_and_its_room_given_back() {
        let dir = tempfile::tempdir().unwrap();
        let room = Room::default();
        let start = Instant::now();
        let done = room.run("hungry", &mut again("guard::tests::hungry"), Some(&dir.path().join("log")), 150, None).unwrap();
        assert!(!done.ok && done.stopped.as_ref().unwrap().contains("of the 150 it may"), "{:?}", done.stopped);
        assert!(start.elapsed() < Duration::from_secs(20) && done.peak > 150);
        assert!(room.shared.held.lock().unwrap().is_empty());
    }

    #[test]
    fn a_program_within_its_limit_ends_by_itself_and_one_that_hangs_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let room = Room::default();
        let done = room.run("hungry", &mut again("guard::tests::hungry"), Some(&dir.path().join("log")), 1500, None).unwrap();
        assert!(done.ok && done.stopped.is_none() && done.peak > 300, "{:?} {}", done.stopped, done.peak);
        let late = room
            .run("hungry", &mut again("guard::tests::hungry"), Some(&dir.path().join("log")), 1500, Some(Duration::from_millis(300)))
            .unwrap();
        assert_eq!(late.stopped.as_deref(), Some("it took too long"));
    }
}
