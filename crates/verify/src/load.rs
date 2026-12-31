//! How many processors the builds and tests may work on now. They share one budget of tokens (the jobserver protocol, which Cargo and the
//! compiler take their threads from): it shrinks while other programs are busy or memory runs low, and grows back after. What
//! has begun is not stopped for it: it takes no more tokens.
use crate::guard::FLOOR;
use jobserver::{Acquired, Client};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Below this much free memory, MB, the budget shrinks (the machine's user opens a project, a page), well before
/// [`crate::guard::FLOOR`], where a program would have to be stopped.
pub const COMFORT: u64 = 5500;
/// What a processor at work on a build or a test takes, MB: so many begin as the free memory holds. A cold build of the core takes 8200 MB
/// on 24.
const EACH: u64 = 350;

pub struct Load {
    client: Client,
    /// All the tokens there are.
    pub most: usize,
    held: Arc<Mutex<Held>>,
    /// Two takers of several tokens could each hold a part and wait for the other's.
    several: Mutex<()>,
    now: Mutex<Working>,
    changed: Condvar,
    /// No processor can be had any more.
    #[cfg(test)]
    pub broken: std::sync::atomic::AtomicBool,
}

/// Who works now.
#[derive(Default)]
struct Working {
    builds: usize,
    /// The processors the tests have.
    tests: usize,
    /// The tokens this program holds for them.
    tokens: usize,
}

/// A build under way: the tests beside it take no more than half of the processors, since the next tests wait for it.
pub struct Building<'a>(&'a Load);

/// Processors a test process works on, given back when dropped.
#[derive(Debug)]
pub struct Share<'a> {
    load: &'a Load,
    tokens: Vec<Acquired>,
    counted: usize,
}

impl Share<'_> {
    pub fn threads(&self) -> usize {
        self.tokens.len()
    }

    fn push(&mut self, token: Acquired) {
        self.tokens.push(token);
        self.load.working().tokens += 1;
    }
}

impl std::fmt::Debug for Load {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Load({})", self.most)
    }
}

#[derive(Default)]
struct Held {
    back: Vec<Acquired>,
    /// How many to keep back, and how many are waited for.
    keep: usize,
    awaited: usize,
    /// Processors the other programs keep busy, smoothed.
    others: f64,
    /// The fewest tokens kept back whatever the load: a build stopped for memory is tried again with few threads.
    narrow: usize,
}

/// The processors left to the rest of the machine at all times.
fn spare(cpus: usize) -> usize {
    cpus.div_ceil(7)
}

/// The tokens to leave in use, of `most`, on a machine whose other programs keep `others` processors busy and that has `free` MB, when `now` are.
fn wanted(most: usize, others: f64, free: u64, now: usize) -> usize {
    let by_load = most.saturating_sub(others.max(0.0).round() as usize);
    let by_memory = if free < COMFORT {
        now.saturating_sub(2)
    } else if free < COMFORT + 1500 {
        now
    } else {
        now + 2
    };
    // One in use besides what each program has of its own: a build goes on, slowly.
    by_load.min(by_memory).clamp(1, most)
}

impl Load {
    pub fn new(cpus: usize) -> Result<Self, String> {
        let most = cpus.saturating_sub(spare(cpus)).max(1);
        let client = Client::new(most).map_err(|e| format!("jobserver: {e}"))?;
        Ok(Self {
            client,
            most,
            held: Arc::default(),
            several: Mutex::default(),
            now: Mutex::default(),
            changed: Condvar::new(),
            #[cfg(test)]
            broken: false.into(),
        })
    }

    /// Cargo started by `command`, and each compiler it starts, take their threads here.
    pub fn share(&self, command: &mut Command) {
        self.client.configure(command);
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn working(&self) -> MutexGuard<'_, Working> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn building(&self) -> Building<'_> {
        self.working().builds += 1;
        Building(self)
    }

    /// Waits for a processor for a test process, and a little for `n` of them: what the load leaves may be fewer.
    pub fn take(&self, n: usize) -> Result<Share<'_>, String> {
        let mut now = self.working();
        while now.builds > 0 && now.tests >= self.half() {
            now = self.changed.wait(now).unwrap_or_else(PoisonError::into_inner);
        }
        let n = if now.builds > 0 { n.min(self.half() - now.tests) } else { n };
        now.tests += n;
        drop(now);
        // Given back whole should a token fail to come.
        let mut share = Share { load: self, tokens: Vec::with_capacity(n), counted: n };
        let _turn = (n > 1).then(|| self.several.lock().unwrap_or_else(PoisonError::into_inner));
        #[cfg(test)]
        if self.broken.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("jobserver: broken by a test".to_owned());
        }
        share.push(self.client.acquire().map_err(|e| format!("jobserver: {e}"))?);
        let start = Instant::now();
        while share.tokens.len() < n && start.elapsed() < Duration::from_secs(5) {
            match self.client.try_acquire() {
                Ok(Some(token)) => share.push(token),
                Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {
                    // Unix jobserver pipes cannot be polled. Wait on a helper
                    // without blocking the test past its budget. A late token
                    // drops with the failed send and goes back to the pool.
                    let (send, receive) = std::sync::mpsc::sync_channel(0);
                    let client = self.client.clone();
                    let missing = n - share.tokens.len();
                    std::thread::spawn(move || {
                        for _ in 0..missing {
                            let Ok(token) = client.acquire() else { break };
                            if send.send(token).is_err() {
                                break;
                            }
                        }
                    });
                    while share.tokens.len() < n {
                        let left = Duration::from_secs(5).saturating_sub(start.elapsed());
                        let Ok(token) = receive.recv_timeout(left) else { break };
                        share.push(token);
                    }
                    break;
                }
                _ => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        Ok(share)
    }

    /// A build begins with `free` MB: it gets as many processors as they hold, and more once it is seen to fit ([`Load::now`]).
    pub fn begin(&self, free: u64) {
        let fit = usize::try_from(free.saturating_sub(FLOOR) / EACH).unwrap_or(self.most).max(1);
        self.keep(&mut self.held(), self.most.saturating_sub(fit));
    }

    /// Takes back what no one else will: a compiler that is stopped takes the tokens it holds with it, and after a few the tests would
    /// wait for ever. Called while no build runs; says how many there were.
    pub fn settle(&self) -> usize {
        let lost = || {
            let back = self.held().back.len();
            let free = self.client.available().unwrap_or(self.most);
            self.most.saturating_sub(back + self.working().tokens + free)
        };
        // One on its way to a test is neither free nor counted for a moment.
        let mut least = lost();
        for _ in 0..3 {
            if least > 0 {
                std::thread::sleep(Duration::from_millis(20));
                least = least.min(lost());
            }
        }
        (0..least).filter(|_| self.client.release_raw().is_ok()).count()
    }

    fn half(&self) -> usize {
        (self.most / 2).max(1)
    }

    /// Leaves `threads` tokens in use whatever the load, or all of them again.
    pub fn narrow(&self, threads: Option<usize>) {
        self.held().narrow = threads.map_or(0, |n| self.most.saturating_sub(n));
    }

    /// Told about once a second how many processors the other programs keep busy and what memory is free, MB.
    pub fn now(&self, others: f64, free: u64) {
        let mut held = self.held();
        held.others += (others - held.others) * 0.4;
        let keep = (self.most - wanted(self.most, held.others, free, self.most - held.back.len())).max(held.narrow);
        self.keep(&mut held, keep);
    }

    /// Keeps `keep` tokens back. Those in use come back when their work is done, and others wait for them too: a compiler has several
    /// threads that do. So each is waited for as they wait, by a thread; one that only asked now and then would never get it.
    fn keep(&self, held: &mut Held, keep: usize) {
        held.keep = keep;
        held.back.truncate(keep);
        while held.back.len() < keep {
            match self.client.try_acquire() {
                Ok(Some(token)) => held.back.push(token),
                _ => break,
            }
        }
        for _ in (held.back.len() + held.awaited)..keep {
            held.awaited += 1;
            let (client, held) = (self.client.clone(), self.held.clone());
            std::thread::spawn(move || {
                let token = client.acquire();
                let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
                held.awaited -= 1;
                // It may not be wanted any more: then it goes back at once.
                if held.back.len() < held.keep {
                    held.back.extend(token);
                }
            });
        }
    }
}

impl Drop for Building<'_> {
    fn drop(&mut self) {
        self.0.working().builds -= 1;
        self.0.changed.notify_all();
    }
}

impl Drop for Share<'_> {
    fn drop(&mut self) {
        let had = self.tokens.len();
        self.tokens.clear();
        let mut now = self.load.working();
        now.tests -= self.counted;
        now.tokens -= had;
        drop(now);
        self.load.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // On Unix a helper can be between taking a token and recording it, even
    // when the pipe briefly has the expected count. Wait for the accounting
    // to balance. Only helpers blocked by a live test can still be waiting.
    fn expect_free(load: &Load, expected: usize) {
        let start = Instant::now();
        loop {
            let held = load.held();
            let tests = load.working().tokens;
            let free = load.client.available().unwrap();
            let settled = (free, held.back.len() + tests + free, held.awaited);
            let want = (expected, load.most, held.keep.saturating_sub(load.most - tests));
            if settled == want || start.elapsed() >= Duration::from_secs(3) {
                assert_eq!(settled, want, "(free, accounted for, waiting)");
                return;
            }
            drop(held);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_budget_follows_the_other_programs_and_the_free_memory() {
        assert_eq!(wanted(24, 0.4, 20_000, 24), 24);
        assert_eq!(wanted(24, 9.6, 20_000, 24), 14, "the others' processors are left to them");
        assert_eq!(wanted(24, 40.0, 20_000, 24), 1, "never none");
        assert_eq!(wanted(24, 0.0, COMFORT - 1, 24), 22, "little memory: fewer, step by step");
        assert_eq!(wanted(24, 0.0, COMFORT + 100, 10), 10, "enough: as it is");
        assert_eq!(wanted(24, 0.0, COMFORT + 2000, 10), 12, "plenty: more again");
    }

    #[test]
    fn tokens_kept_back_come_back() {
        let load = Load::new(8).unwrap();
        assert_eq!(load.most, 6);
        load.now(0.0, 1000);
        expect_free(&load, 4);
        let mine = load.take(3).unwrap();
        assert_eq!(mine.threads(), 3);
        (0..5).for_each(|_| load.now(0.0, 1000));
        expect_free(&load, 0);
        drop(mine);
        (0..5).for_each(|_| load.now(0.0, 20_000));
        expect_free(&load, 6);
        load.narrow(Some(2));
        load.now(0.0, 20_000);
        expect_free(&load, 2);
    }

    #[test]
    fn a_build_begins_with_what_the_memory_holds() {
        let load = Load::new(28).unwrap();
        load.begin(FLOOR + 4 * EACH);
        expect_free(&load, 4);
        load.now(0.0, COMFORT + 2000);
        expect_free(&load, 6);
        load.begin(0);
        expect_free(&load, 1);
        load.begin(30_000);
        expect_free(&load, 24);
    }

    #[test]
    fn tokens_that_ended_with_a_stopped_program_come_back() {
        let load = Load::new(8).unwrap();
        let mine = load.take(2).unwrap();
        for _ in 0..3 {
            load.client.acquire().unwrap().drop_without_releasing();
        }
        assert_eq!(load.client.available().unwrap(), 1);
        assert_eq!(load.settle(), 3);
        assert_eq!((load.client.available().unwrap(), load.settle()), (4, 0));
        drop(mine);
        assert_eq!((load.client.available().unwrap(), load.settle()), (6, 0));
    }

    /// The processors in use follow the free memory while the work goes on, down and up again.
    #[test]
    fn as_many_work_at_once_as_the_memory_lets() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let load = Load::new(14).unwrap();
        let (busy, ended) = (AtomicUsize::new(0), AtomicBool::new(false));
        std::thread::scope(|scope| {
            for _ in 0..load.most {
                scope.spawn(|| {
                    while !ended.load(Ordering::Relaxed) {
                        let share = load.take(1).unwrap();
                        busy.fetch_add(1, Ordering::Relaxed);
                        std::thread::sleep(Duration::from_millis(5));
                        busy.fetch_sub(1, Ordering::Relaxed);
                        drop(share);
                    }
                });
            }
            // The tokens change hands as the machine gets to it, which other tests may keep busy: until they have, for 20 s at most.
            let most = |free, reached: fn(usize) -> bool| {
                let mut seen = 0;
                for _ in 0..200 {
                    load.now(0.0, free);
                    std::thread::sleep(Duration::from_millis(60));
                    let at_work = (0..40).map(|_| {
                        std::thread::sleep(Duration::from_millis(1));
                        busy.load(Ordering::Relaxed)
                    });
                    seen = at_work.max().unwrap_or_default();
                    if reached(seen) {
                        break;
                    }
                }
                seen
            };
            let (little, plenty) = (most(1000, |n| n <= 1), most(20_000, |n| n > 6));
            ended.store(true, Ordering::Relaxed);
            assert!(little <= 1 && plenty > 6, "{little} at work with little memory, {plenty} with plenty");
        });
        // What was kept back comes back too.
        let all = || (load.working().tokens, load.client.available().unwrap()) == (0, load.most);
        for _ in 0..400 {
            load.now(0.0, 20_000);
            if all() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(all(), "{} free of {}", load.client.available().unwrap(), load.most);
    }

    #[test]
    fn the_tests_beside_a_build_take_half() {
        let load = Load::new(8).unwrap();
        let building = load.building();
        let first = load.take(3).unwrap();
        std::thread::scope(|scope| {
            let second = scope.spawn(|| drop(load.take(1)));
            std::thread::sleep(Duration::from_millis(50));
            assert!(!second.is_finished() && load.working().tests == 3, "the build has the other half");
            drop(building);
        });
        drop(first);
        assert_eq!((load.working().tests, load.client.available().unwrap()), (0, 6));
    }
}
