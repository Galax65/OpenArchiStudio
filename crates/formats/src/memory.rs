//! What `memory` has beside its part in `openarchistudio-geometry`.

pub use openarchistudio_geometry::memory::*;

/// A meter for the tests: each test runs on a thread of its own, so what it says is the thread's.
#[cfg(test)]
pub(crate) mod testing {
    use super::Budget;
    use super::MARGIN;
    use super::Meter;
    use super::PROJECT;
    use std::cell::Cell;

    thread_local! {
        static USED: Cell<usize> = const { Cell::new(0) };
        static FREE: Cell<Option<u64>> = const { Cell::new(None) };
    }

    /// A meter that says `free` is free, and counts a megabyte allocated each time it is asked.
    pub(crate) fn fake(free: Option<u64>) -> Meter {
        FREE.with(|f| f.set(free));
        USED.with(|u| u.set(0));
        Meter { used: || USED.with(|u| u.replace(u.get() + (1 << 20))), free: || FREE.with(Cell::get) }
    }

    /// A budget of `room` bytes on the fake meter: it runs out after about `room` megabytes' worth of checks.
    pub(crate) fn budget(room: u64) -> Budget {
        Budget::with(&fake(Some(MARGIN + room)), 0, PROJECT).ok().flatten().unwrap_or_else(Budget::none)
    }
}
