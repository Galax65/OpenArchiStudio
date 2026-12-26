//! How far a long command has got, and whether whoever waits for it has given up: what a front end shows while it opens a big
//! project on a thread of its own, and its Cancel. A session holds one ([`crate::engine::Session::progress`]); a command that
//! reads a file passes it to the read's [`crate::memory::Budget`], so every place a read checks its memory is a place it stops
//! when cancelled, with nothing changed.

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

/// What a cancelled command says.
pub const CANCELLED: &str = "cancelled";

/// A long command's progress: the stage it is at, how much of it is done of how much, and whether to stop.
#[derive(Debug, Default)]
pub struct Progress {
    // Publish a stage and its counter reset together. A reader must never see
    // the previous counter paired with a smaller total from the new stage.
    stage: Mutex<Stage>,
    done: AtomicU64,
    cancel: AtomicBool,
}

#[derive(Debug, Default)]
struct Stage {
    name: &'static str,
    total: u64,
    range: Option<(u8, u8)>,
}

impl Progress {
    pub fn new() -> Progress {
        Progress::default()
    }

    /// A new stage, `total` steps long (0: not counted).
    pub fn stage(&self, stage: &'static str, total: u64) {
        self.begin(Stage { name: stage, total, range: None });
    }

    /// The estimated share of a multi-stage job, in percent. Uncounted
    /// stages hold at their start instead of resetting the whole bar.
    pub fn phase(&self, name: &'static str, total: u64, start: u8, end: u8) {
        debug_assert!(start <= end && end <= 100);
        self.begin(Stage { name, total, range: Some((start, end)) });
    }

    fn begin(&self, next: Stage) {
        if let Ok(mut stage) = self.stage.lock() {
            self.done.store(0, Ordering::Relaxed);
            *stage = next;
        }
    }

    /// Switch the current phase from items to work batches before the first step.
    pub fn count_in_batches(&self, batches: usize) {
        if let Ok(mut stage) = self.stage.lock() {
            stage.total = batches as u64;
        }
    }

    /// `n` more steps of the stage done.
    pub fn step(&self, n: u64) {
        self.done.fetch_add(n, Ordering::Relaxed);
    }

    /// Fraction of the whole job when known, otherwise of the current stage.
    pub fn now(&self) -> (&'static str, Option<f32>) {
        let Ok(stage) = self.stage.lock() else { return ("", None) };
        let done = self.done.load(Ordering::Relaxed).min(stage.total);
        let fraction = (stage.total > 0).then(|| (done as f64 / stage.total as f64) as f32);
        let progress = stage
            .range
            .map_or(fraction, |(start, end)| Some((f32::from(start) + f32::from(end - start) * fraction.unwrap_or_default()) / 100.));
        (stage.name, progress)
    }

    /// Asks the command to stop at the next place it looks.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// An error once cancelled.
    pub fn check(&self) -> Result<(), String> {
        if self.cancelled() { Err(CANCELLED.into()) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_says_its_stage_and_fraction_and_stops_once_cancelled() {
        let p = Progress::new();
        assert_eq!(p.now(), ("", None));
        p.stage("Reading elements", 4);
        p.step(1);
        assert_eq!(p.now(), ("Reading elements", Some(0.25)));
        p.step(10);
        assert_eq!(p.now().1, Some(1.0), "never past the whole");
        assert!(p.check().is_ok());
        p.cancel();
        assert_eq!(p.check(), Err(CANCELLED.to_string()));
    }
}
