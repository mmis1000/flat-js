//! Limits how much work the backtracking matcher may do.

use core::cell::Cell;

thread_local! {
    static LEFT: Cell<u64> = const { Cell::new(u64::MAX) };
}

/// Allow this many steps from now on. Once they are used up, matching fails until the next call.
pub fn set(steps: u64) {
    LEFT.set(steps);
}

/// The steps that are left. Zero means that matching gave up, so its result is meaningless.
pub fn left() -> u64 {
    LEFT.get()
}

#[inline(always)]
pub(crate) fn spend(steps: u64) -> bool {
    let left = LEFT.get().saturating_sub(steps);
    LEFT.set(left);
    left != 0
}
