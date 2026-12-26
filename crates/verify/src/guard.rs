//! Programs run under a watch of the machine's memory: a build or a test run that would take what the user's own programs need is
//! stopped, and starts only once there is room for it. One thread looks at every process five times a second; it also tells
//! [`Load`] what the other programs do.
use crate::load::Load;
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// With less free than this, MB, for a few seconds, a program is stopped: the last one started, whose work is the least. With less
/// than half of it, at once.
pub const FLOOR: u64 = 3000;
const PATIENCE: Duration = Duration::from_secs(3);
/// A check that runs alone starts with this much free above the floor: a build of what changed little takes no more, and the threads
/// of a larger one follow the memory.
const ALONE: u64 = 1500;
const TICK: Duration = Duration::from_millis(200);
/// Stopping a program that holds less, MB, would help nothing.
const WORTH: u64 = 400;

/// The machine's memory as the programs running share it.
#[derive(Clone)]
pub struct Room {
    shared: Arc<Shared>,
}

struct Shared {
    jobs: Mutex<Vec<Job>>,
    left: Condvar,
    load: Option<Arc<Load>>,
}

#[derive(Default)]
struct Job {
    id: u64,
    /// What it may take, what it is expected to and what it and all it started hold now, MB.
    most: u64,
    expected: u64,
    used: u64,
    peak: u64,
    roots: BTreeSet<Pid>,
    /// Each process's processor time, ms.
    spent: HashMap<Pid, u64>,
    stopped: Option<String>,
}

/// A place in the memory, given back when dropped.
pub struct Place<'a> {
    room: &'a Room,
    id: u64,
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

fn free() -> Result<u64, String> {
    let mut system = System::new().map_err(|e| format!("the machine's memory can't be read: {e}"))?;
    system.refresh_memory();
    Ok(mb(system.available_memory()))
}

/// The programs `roots` and everything they started, by what each says its parent is. Windows gives a dead program's number to a
/// new one, and with it the children the dead one left: those are older than the new one, and are the user's.
fn tree(system: &System, roots: &BTreeSet<Pid>) -> Vec<Pid> {
    let mut children: HashMap<Pid, Vec<(Pid, u64)>> = HashMap::new();
    for (pid, p) in system.processes() {
        if let Some(parent) = p.parent() {
            children.entry(parent).or_default().push((*pid, p.start_time()));
        }
    }
    let mut found: Vec<Pid> = roots.iter().copied().collect();
    let mut seen = roots.clone();
    let mut from = 0;
    while let Some(parent) = found.get(from).copied() {
        from += 1;
        let Some(born) = system.process(parent).map(sysinfo::Process::start_time) else { continue };
        let own = children.get(&parent).into_iter().flatten().filter(|(_, start)| *start >= born);
        found.extend(own.map(|(pid, _)| *pid).filter(|pid| seen.insert(*pid)));
    }
    found
}

impl Shared {
    fn jobs(&self) -> MutexGuard<'_, Vec<Job>> {
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Looks at the machine until nobody holds `shared`.
fn watch(shared: &Weak<Shared>) {
    let Ok(mut system) = System::new() else { return };
    let (mut low, mut paced): (Option<Instant>, Option<Instant>) = (None, None);
    loop {
        std::thread::sleep(TICK);
        let Some(shared) = shared.upgrade() else { return };
        if shared.jobs().is_empty() {
            (low, paced) = (None, None);
            continue;
        }
        system.refresh_memory();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_memory().with_cpu());
        let free = mb(system.available_memory());
        let mut ours: BTreeSet<Pid> = sysinfo::get_current_pid().ok().into_iter().collect();
        let mut jobs = shared.jobs();
        for job in jobs.iter_mut() {
            let family = tree(&system, &job.roots);
            job.used = mb(family.iter().filter_map(|pid| system.process(*pid)).map(sysinfo::Process::memory).sum());
            job.peak = job.peak.max(job.used);
            job.spent.extend(family.iter().filter_map(|pid| Some((*pid, system.process(*pid)?.accumulated_cpu_time()))));
            ours.extend(&family);
            if job.used > job.most {
                job.stop(&system, format!("it took {} MB of the {} it may", job.used, job.most));
            }
        }
        if free >= FLOOR {
            low = None;
        } else if free < FLOOR / 2 || low.get_or_insert_with(Instant::now).elapsed() > PATIENCE {
            if let Some(job) = jobs.iter_mut().rev().find(|j| j.used > WORTH && j.stopped.is_none()) {
                job.stop(&system, format!("the machine had {free} MB left"));
            }
            low = None;
        }
        drop(jobs);
        if let Some(load) = &shared.load
            && paced.is_none_or(|at| at.elapsed() > Duration::from_secs(1))
        {
            // The first look at a process says nothing of its processor time yet.
            let idle = |pid: &Pid| pid.as_u32() == 0 || ours.contains(pid);
            let busy: f32 = system.processes().iter().filter(|(pid, _)| !idle(pid)).map(|(_, p)| p.cpu_usage()).sum();
            load.now(if paced.is_some() { f64::from(busy) / 100.0 } else { 0.0 }, free);
            paced = Some(Instant::now());
        }
    }
}

impl Job {
    fn stop(&mut self, system: &System, why: String) {
        if self.stopped.is_some() {
            return;
        }
        self.stopped = Some(why);
        // Its own first, so that they start nothing more.
        for process in tree(system, &self.roots).iter().filter_map(|pid| system.process(*pid)) {
            process.kill();
        }
    }
}

impl Room {
    pub fn new(load: Option<Arc<Load>>) -> Self {
        let shared = Arc::new(Shared { jobs: Mutex::default(), left: Condvar::new(), load });
        let watched = Arc::downgrade(&shared);
        std::thread::spawn(move || watch(&watched));
        Self { shared }
    }

    /// Waits until the `expected` MB fit beside what the other programs are expected to take, and keeps them. A check that runs
    /// alone starts with less: the threads it gets follow the memory. `whole` waits for all of it.
    pub fn enter(&self, what: &str, most: u64, expected: u64, whole: bool) -> Result<Place<'_>, String> {
        let mut jobs = self.shared.jobs();
        let mut told = false;
        loop {
            let owed: u64 = jobs.iter().map(|j| j.expected.saturating_sub(j.used)).sum();
            let room = free()?.saturating_sub(owed + FLOOR);
            let required = if jobs.is_empty() && !whole { expected.min(ALONE) } else { expected };
            if room >= required {
                let id = jobs.iter().map(|j| j.id + 1).max().unwrap_or(0);
                jobs.push(Job { id, most, expected, ..Job::default() });
                return Ok(Place { room: self, id });
            }
            if !told {
                println!("       {what} waits: it needs {required} MB to start and there is room for {room}");
                told = true;
            }
            jobs = self.shared.left.wait_timeout(jobs, Duration::from_secs(2)).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Runs `command` with its messages in `log` and its output beside it (`.out`), or as this program's own, and stops it with all it started when they hold more than
    /// `most` MB together, or the machine runs short, or `until` passes.
    pub fn run(&self, command: &mut Command, log: Option<&Path>, place: &Place, until: Option<Duration>) -> std::io::Result<Done> {
        if let Some(log) = log {
            command.stdin(Stdio::null()).stdout(File::create(log.with_extension("out"))?).stderr(File::create(log)?);
        }
        let start = Instant::now();
        let mut child = command.spawn()?;
        place.add(child.id());
        let mut pause = Duration::from_millis(2);
        let mut late = false;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if !late && until.is_some_and(|t| start.elapsed() > t) {
                late = true;
                place.stop("it took too long");
                child.kill()?;
            }
            // A program of nothing to do ends in milliseconds; a build is asked less often.
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(50));
        };
        let (stopped, peak, cpu) = place.said();
        Ok(Done { ok: status.success() && stopped.is_none(), stopped, peak, cpu })
    }
}

impl Place<'_> {
    fn job<T: Default>(&self, f: impl FnOnce(&mut Job) -> T) -> T {
        self.room.shared.jobs().iter_mut().find(|j| j.id == self.id).map(f).unwrap_or_default()
    }

    /// Counts the program `pid`, and all it starts, here.
    pub fn add(&self, pid: u32) {
        self.job(|j| j.roots.insert(Pid::from_u32(pid)));
    }

    pub fn remove(&self, pid: u32) {
        self.job(|j| j.roots.remove(&Pid::from_u32(pid)));
    }

    /// Why what runs here was stopped, the most it held, MB, and the processor time it took, seconds.
    pub fn said(&self) -> (Option<String>, u64, f64) {
        self.job(|j| (j.stopped.clone(), j.peak, j.spent.values().sum::<u64>() as f64 / 1000.0))
    }

    pub fn stopped(&self) -> bool {
        self.job(|j| j.stopped.is_some())
    }

    fn stop(&self, why: &str) {
        let mut system = System::new().ok();
        if let Some(system) = &mut system {
            system.refresh_processes(ProcessesToUpdate::All, true);
            self.job(|j| j.stop(system, why.to_owned()));
        }
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.room.shared.jobs().retain(|j| j.id != self.id);
        self.room.shared.left.notify_all();
    }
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

    fn fed(most: u64, until: Option<Duration>) -> Done {
        let dir = tempfile::tempdir().unwrap();
        let room = Room::new(None);
        let place = room.enter("hungry", most, 100, false).unwrap();
        let done = room.run(&mut again("guard::tests::hungry"), Some(&dir.path().join("log")), &place, until).unwrap();
        drop(place);
        assert!(room.shared.jobs().is_empty(), "its room is given back");
        done
    }

    #[test]
    fn a_program_that_takes_more_than_it_may_is_stopped() {
        let start = Instant::now();
        let done = fed(150, None);
        assert!(!done.ok && done.stopped.as_ref().unwrap().contains("of the 150 it may"), "{:?}", done.stopped);
        assert!(start.elapsed() < Duration::from_secs(20) && done.peak > 150);
    }

    #[test]
    fn a_program_within_its_limit_ends_by_itself_and_one_that_hangs_is_stopped() {
        let done = fed(1500, None);
        assert!(done.ok && done.stopped.is_none() && done.peak > 300, "{:?} {}", done.stopped, done.peak);
        let late = fed(1500, Some(Duration::from_millis(300)));
        assert_eq!(late.stopped.as_deref(), Some("it took too long"));
    }
}
