//! Work independent of the model, used only by the core's tests.
use rayon::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

mod inputs;
pub use inputs::hostile_parameters;

/// Run each index exactly once. Compiling Rayon against a single callback type keeps the worker code independent
/// of the model and of the closure types in the individual tests.
pub fn for_each(count: usize, run: &(dyn Fn(usize) + Sync)) {
    // The verifier budgets Rayon's pool per test process. Leave processors free under plain Cargo too.
    let available = std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(4).max(1));
    let workers = count.min(available).min(rayon::current_num_threads());
    if workers <= 1 {
        return (0..count).for_each(run);
    }
    let next = AtomicUsize::new(0);
    (0..workers).into_par_iter().for_each(|_| {
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= count {
                break;
            }
            run(i);
        }
    });
}
