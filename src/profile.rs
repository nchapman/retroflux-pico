//! Optional per-thread work counts, separate from machine state.

use std::cell::Cell;

thread_local! {
    static STEPS: Cell<[u64; 2]> = const { Cell::new([0; 2]) };
}

pub(crate) fn step(update: bool) {
    STEPS.with(|steps| {
        let mut counts = steps.get();
        counts[usize::from(update)] += 1;
        steps.set(counts);
    });
}

/// Drain counts for the current thread, including zeroes for idle buckets.
pub fn take() -> [(&'static str, u64); 2] {
    let [idle, update] = STEPS.replace([0; 2]);
    [("dist.vm.idle", idle), ("dist.vm.update", update)]
}
