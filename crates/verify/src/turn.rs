//! One heavy run at a time on the machine, whatever checkout or session it is of: two would each take the processors and the memory for
//! theirs. What a run starts goes on in its turn, one after another there too: a script under `cargo verify within` may call
//! `cargo verify`, and would wait for itself otherwise.
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::Command;
use sysinfo::{Pid, ProcessesToUpdate, System};

/// Says to what a run starts whose turn it is in: the number of that process, and how many turns there are over its own.
const UNDER: &str = "OPENARCHISTUDIO_VERIFY_UNDER";

/// Held until dropped.
#[derive(Debug)]
pub struct Turn {
    _lock: File,
    level: usize,
}

/// Where the locks are: a folder every session and every user has alike, which the temporary one need not be.
fn folder() -> PathBuf {
    let shared = std::env::var_os("PROGRAMDATA").filter(|_| cfg!(windows)).map(|data| Path::new(&data).join("openarchistudio-verify"));
    shared.filter(|dir| std::fs::create_dir_all(dir).is_ok()).unwrap_or_else(std::env::temp_dir)
}

fn alive(pid: u32) -> bool {
    let pid = Pid::from_u32(pid);
    // One that can't be seen is taken for alive: waiting for the run this one is of would never end.
    let Ok(mut system) = System::new() else { return true };
    system.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    system.process(pid).is_some()
}

/// The level of a run that `under` says is started by another: nothing where that one has ended.
fn level(under: Option<&str>) -> usize {
    let read = under.and_then(|u| u.split_once(' ')).and_then(|(pid, over)| Some((pid.parse().ok()?, over.parse::<usize>().ok()?)));
    read.filter(|(pid, _)| alive(*pid)).map_or(0, |(_, over)| over + 1)
}

/// Waits for the turn of a run called `what`.
pub fn take(what: &str) -> Result<Turn, String> {
    take_in(&folder(), std::env::var(UNDER).ok().as_deref(), what)
}

fn take_in(folder: &Path, under: Option<&str>, what: &str) -> Result<Turn, String> {
    let level = level(under);
    let at = folder.join(format!("openarchistudio-verify-{level}"));
    let path = at.with_extension("lock");
    let said = |e: std::io::Error| format!("{}: {e}", path.display());
    // Another user's can only be read, which is enough to lock it.
    let lock = File::options().write(true).create(true).truncate(false).open(&path).or_else(|_| File::open(&path)).map_err(said)?;
    let who = at.with_extension("txt");
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            let other = std::fs::read_to_string(&who).unwrap_or_default();
            println!("       another run is under way ({}): this one goes on after it", other.trim());
            lock.lock().map_err(said)?;
        }
        Err(TryLockError::Error(e)) => return Err(said(e)),
    }
    // Only for the message above.
    let _ = std::fs::write(who, format!("cargo verify {what}, process {}", std::process::id()));
    Ok(Turn { _lock: lock, level })
}

impl Turn {
    /// What `command` starts goes on in this turn.
    pub fn share(&self, command: &mut Command) {
        command.env(UNDER, self.under());
    }

    fn under(&self) -> String {
        format!("{} {}", std::process::id(), self.level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn runs_go_one_after_another_and_what_one_starts_goes_on_in_its_turn() {
        let dir = tempfile::tempdir().unwrap();
        let take = |under: Option<&str>| take_in(dir.path(), under, "all").unwrap();
        let first = take(None);
        let own = first.under();
        std::thread::scope(|scope| {
            // Of another session, and one whose parent has ended: a process number no system gives.
            let others = [None, Some("4294967294 0")].map(|under| scope.spawn(move || drop(take(under))));
            let nested = take(Some(&own));
            assert_eq!((first.level, nested.level), (0, 1));
            let sibling = scope.spawn(|| drop(take(Some(&own))));
            drop(take(Some(&nested.under())));
            std::thread::sleep(Duration::from_millis(200));
            assert!(!sibling.is_finished(), "two that one run starts go one after another");
            assert!(others.iter().all(|o| !o.is_finished()), "another run waits for the whole of the first");
            drop(nested);
            sibling.join().unwrap();
            assert!(others.iter().all(|o| !o.is_finished()));
            drop(first);
        });
        let who = std::fs::read_to_string(dir.path().join("openarchistudio-verify-0.txt")).unwrap();
        assert!(who.starts_with("cargo verify all, process "), "{who}");
    }

    #[test]
    fn a_turn_ends_with_its_process() {
        assert_eq!(level(None), 0);
        assert_eq!(level(Some("nonsense")), 0);
        assert_eq!(level(Some(&format!("{} 2", std::process::id()))), 3);
    }
}
