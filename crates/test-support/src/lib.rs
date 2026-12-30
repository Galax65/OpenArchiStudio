//! Work independent of the model, used only by the core's tests.
use rayon::prelude::*;
use std::sync::atomic::{AtomicUsize, Ordering};

mod inputs;
pub use inputs::hostile_parameters;

/// Each case is independent. Share the runner's pool with the parallel parts of each drawing.
pub fn at_once<T: Copy + Sync>(cases: impl IntoIterator<Item = T>, run: impl Fn(T) + Sync) {
    let cases = Vec::from_iter(cases);
    for_each(cases.len(), &|i| run(cases[i]));
}

/// Run each index exactly once. Compiling Rayon against a single callback type keeps the worker code independent
/// of the model and of the closure types in the individual tests.
pub fn for_each(count: usize, run: &(dyn Fn(usize) + Sync)) {
    // The verifier budgets Rayon's pool per test process. Leave processors free under plain Cargo too.
    let available = std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(4).max(1));
    // The verifier already reserved processors and set both limits for
    // this process. Reserving four again leaves small runners serial.
    let budget = std::env::var("P_THREADS").ok().and_then(|n| n.parse::<usize>().ok()).filter(|&n| n > 0).unwrap_or(available);
    let workers = count.min(budget).min(rayon::current_num_threads());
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
