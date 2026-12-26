//! Live bytes allocated by an OpenArchiStudio program. The system allocator
//! handles the requests, including zeroed buffers and in-place resizing.
//! A busy importer should not make every worker write to one cache line.
//!
//! A block may be moved or freed on another thread. Only the sum of the
//! wrapping deltas has meaning, so the same block can use different lanes.
//! No allocation, callback, OS call, fallible arithmetic or logging while
//! holding a lane. The allocator itself is always outside the critical section.

use interloc::{AllocAction, AllocMonitor, InterAlloc, Layout};
use std::alloc::System;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[repr(align(128))]
struct Lane {
    busy: AtomicBool,
    delta: AtomicUsize,
}
impl Lane {
    #[inline(always)]
    fn lock(&self) {
        while self.busy.swap(true, Ordering::Acquire) {
            while self.busy.load(Ordering::Relaxed) {
                std::hint::spin_loop();
            }
        }
    }

    #[inline(always)]
    fn release(&self) {
        self.busy.store(false, Ordering::Release);
    }
}

const COUNT: usize = usize::BITS as usize;
pub struct Live {
    lanes: [Lane; COUNT],
    active: AtomicUsize,
}
impl Live {
    const fn new() -> Self {
        Self { lanes: [const { Lane { busy: AtomicBool::new(false), delta: AtomicUsize::new(0) } }; COUNT], active: AtomicUsize::new(0) }
    }

    fn allocated(&self) -> usize {
        loop {
            let mask = self.active.load(Ordering::SeqCst);
            if let Some(total) = self.snapshot(mask) {
                return total;
            }
        }
    }

    fn snapshot(&self, mask: usize) -> Option<usize> {
        // Writers take just one lane. All readers take active lanes in the
        // same order. No inactive lane can have received a delta.
        let mut total = 0usize;
        let mut bits = mask;
        while bits != 0 {
            let lane = &self.lanes[bits.trailing_zeros() as usize];
            bits &= bits.wrapping_sub(1);
            lane.lock();
            total = total.wrapping_add(lane.delta.load(Ordering::Relaxed));
        }
        // Check before releasing anything. A first write may have published
        // a lane during this pass. Bits never clear, so at most COUNT such
        // retries are possible for the entire lifetime of one reader.
        let unchanged = self.active.load(Ordering::SeqCst) == mask;
        let mut bits = mask;
        while bits != 0 {
            let index = bits.trailing_zeros() as usize;
            bits &= bits.wrapping_sub(1);
            self.lanes[index].release();
        }
        unchanged.then_some(total)
    }

    #[inline(always)]
    fn add(&self, delta: usize) {
        // Use the stack only as a cheap distribution hint. Neither thread
        // identity nor the original allocator's slot is needed on free.
        let page = std::ptr::from_ref(&delta).addr() as u64 >> 19;
        let key = page.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - COUNT.ilog2());
        self.update(key as usize, delta);
    }

    #[inline(always)]
    fn update(&self, key: usize, delta: usize) {
        let index = key % COUNT;
        let lane = &self.lanes[index];
        // Publish before the first write. The shared cache line is read-only
        // on all subsequent updates, even when deallocating a foreign block.
        let bit = 1usize << index;
        if self.active.load(Ordering::Acquire) & bit == 0 {
            self.active.fetch_or(bit, Ordering::SeqCst);
        }
        lane.lock();
        let value = lane.delta.load(Ordering::Relaxed);
        lane.delta.store(value.wrapping_add(delta), Ordering::Relaxed);
        lane.release();
    }
}

impl AllocMonitor for Live {
    #[inline(always)]
    fn monitor(&self, layout: Layout, action: AllocAction) {
        match action {
            AllocAction::AllocResult { ptr } | AllocAction::AllocZeroedResult { ptr } if !ptr.is_null() => self.add(layout.size()),
            AllocAction::ReallocResult { ptr, new_size } if !ptr.is_null() => self.add(new_size.wrapping_sub(layout.size())),
            AllocAction::DeallocResult => self.add(layout.size().wrapping_neg()),
            _ => {}
        }
    }
}

static LIVE: Live = Live::new();

pub type Allocator = InterAlloc<'static, System, Live>;

pub const fn system() -> Allocator {
    InterAlloc { inner: System, monitor: &LIVE }
}

/// Bytes in live allocations for the reader's memory budget.
pub fn allocated() -> usize {
    LIVE.allocated()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heap_lanes_reject_a_snapshot_missing_a_newly_active_lane() {
        let live = Live::new();
        live.update(1, 200);
        let earlier = live.active.load(Ordering::SeqCst);
        live.update(COUNT - 1, 20usize.wrapping_neg());
        assert_eq!(live.snapshot(earlier), None);
        assert_eq!(live.allocated(), 180);
        live.update(1, 180usize.wrapping_neg());
        assert_eq!(live.allocated(), 0);
    }

    #[test]
    fn heap_lanes_include_every_bit_of_a_full_mask() {
        let live = Live::new();
        assert_eq!(live.allocated(), 0);
        for i in (0..COUNT).rev() {
            live.update(i, 1);
            assert_eq!(live.allocated(), COUNT - i);
        }
        assert_eq!(live.active.load(Ordering::SeqCst), usize::MAX);
    }

    #[test]
    fn heap_lanes_balance_transfers_even_if_a_lane_goes_negative() {
        let live = Live::new();
        live.update(1, 200);
        live.update(2, 20usize.wrapping_neg());
        assert_eq!(live.allocated(), 180);
        live.update(3, 180usize.wrapping_neg());
        assert_eq!(live.allocated(), 0);
    }

    #[test]
    fn heap_lanes_count_only_successful_allocations_and_the_change_of_size() {
        let live = Live::new();
        let data = Layout::from_size_align(120, 8).unwrap();
        let small = Layout::from_size_align(64, 8).unwrap();
        let ptr = std::ptr::dangling_mut::<u8>();
        live.monitor(data, AllocAction::Alloc);
        live.monitor(data, AllocAction::AllocResult { ptr: std::ptr::null_mut() });
        assert_eq!(live.allocated(), 0);
        live.monitor(data, AllocAction::AllocZeroedResult { ptr });
        live.monitor(data, AllocAction::ReallocResult { ptr: std::ptr::null_mut(), new_size: 200 });
        assert_eq!(live.allocated(), 120);
        live.monitor(data, AllocAction::ReallocResult { ptr, new_size: 64 });
        assert_eq!(live.allocated(), 64);
        live.monitor(small, AllocAction::DeallocResult);
        assert_eq!(live.allocated(), 0);
    }

    #[test]
    fn heap_lanes_measure_all_live_threads_and_keep_their_deallocations() {
        let live = Live::new();
        let gate = std::sync::Barrier::new(9);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..1_000 {
                        live.add(4);
                    }
                    gate.wait();
                    gate.wait();
                    for _ in 0..1_000 {
                        live.add(4usize.wrapping_neg());
                    }
                });
            }
            gate.wait();
            let total = live.allocated();
            gate.wait();
            assert_eq!(total, 32_000);
        });
        assert_eq!(live.allocated(), 0);
    }
}
