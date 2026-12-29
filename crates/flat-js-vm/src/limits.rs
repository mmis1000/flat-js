//! Limits on what a script may use.
//!
//! The host runs a VM in slices of `fuel` instructions, but one instruction can do a lot of native work. That
//! work is counted here in units of roughly a nanosecond to ten: a slice ends early once it did
//! `SLICE_WORK`, and a single operation that needs more than the limit is abandoned, which ends the run.
//!
//! The counters are per WebAssembly instance, so VMs that share an instance share its limits.

use core::cell::Cell;

/// Native work after which a slice ends, even if there is fuel left
const SLICE_WORK: u64 = 4_000_000;
/// An array or string this long makes a built-in worth counting
pub const LONG: usize = 1000;
const DEFAULT_OPERATION_LIMIT: u64 = 400_000_000;
/// The heap may grow this far before its size alone triggers a collection
const MIN_COLLECT_BYTES: usize = 48 << 20;
const MAX_BUFFER_BYTES: usize = 1 << 30;
/// What `has_room` makes sure of: one character as `%F0%9F%98%80`
const TEXT_ROOM: usize = 12;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Exceeded {
    /// One operation did more native work than allowed.
    Work,
    Memory,
}

thread_local! {
    static WORK: Cell<u64> = const { Cell::new(0) };
    static OPERATION_LIMIT: Cell<u64> = const { Cell::new(DEFAULT_OPERATION_LIMIT) };
    static EXCEEDED: Cell<Option<Exceeded>> = const { Cell::new(None) };
    static MEMORY_LIMIT: Cell<usize> = const { Cell::new(usize::MAX) };
    static COLLECT_AT: Cell<usize> = const { Cell::new(MIN_COLLECT_BYTES) };
    static IS_SHORT: Cell<bool> = const { Cell::new(false) };
}

pub fn set_operation_limit(units: u64) {
    OPERATION_LIMIT.set(units);
}

/// Count native work. False means that the operation must stop with any result: the run is over.
#[inline]
pub fn spend(units: u64) -> bool {
    let work = WORK.get().saturating_add(units);
    WORK.set(work);
    if work <= OPERATION_LIMIT.get() {
        return true;
    }
    exceed(EXCEEDED.get().unwrap_or(Exceeded::Work));
    false
}

/// Count a linear search, which built-ins may do once for each of many keys. They have no way to stop half way,
/// so this traps if it is too much. That ends the instance; `work_exceeded` tells the host why.
#[inline(always)]
pub fn scan(len: usize) {
    if len >= LONG {
        scan_long(len);
    }
}

#[cold]
#[inline(never)]
fn scan_long(len: usize) {
    if !spend(len as u64 / 8) {
        panic!("too much work");
    }
}

/// Count a copy of all entries of a list or an object. If it is too much, the run ends after the copy.
#[inline]
pub fn copied(len: usize) {
    if len >= LONG {
        spend(len as u64 * 8);
    }
}

#[inline(always)]
pub fn scanned<T>(list: &[T]) -> &[T] {
    scan(list.len());
    list
}

#[inline(always)]
pub fn scanned_mut<T>(list: &mut [T]) -> &mut [T] {
    scan(list.len());
    list
}

/// Whether the slice should end because of native work or an exceeded limit
#[inline(always)]
pub fn slice_is_over() -> bool {
    WORK.get() >= SLICE_WORK
}

/// Resolve the two hot thread-local addresses once per dispatch. Native calls
/// and collections still update these same cells during the slice.
pub(crate) struct Counters<'a> {
    work: &'a Cell<u64>,
    collect_at: &'a Cell<usize>,
}

#[inline(always)]
pub(crate) fn with_counters<T>(f: impl FnOnce(Counters<'_>) -> T) -> T {
    WORK.with(|work| COLLECT_AT.with(|collect_at| f(Counters { work, collect_at })))
}

impl Counters<'_> {
    /// A fused sequence may only cross a native call that fits this slice.
    #[inline]
    pub(crate) fn fits_work(&self, units: u64) -> bool {
        let next = self.work.get().saturating_add(units);
        next < SLICE_WORK && next <= OPERATION_LIMIT.get()
    }

    #[inline(always)]
    pub(crate) fn slice_is_over(&self) -> bool { self.work.get() >= SLICE_WORK }

    #[inline(always)]
    pub(crate) fn collection_is_due(&self) -> bool { memory::live() >= self.collect_at.get() }
}

/// Start counting for a new slice.
pub fn start_slice() {
    WORK.set(0);
    EXCEEDED.set(None);
}

#[inline(always)]
pub fn exceeded() -> bool {
    EXCEEDED.get().is_some()
}

/// Run a regular expression match under what is left of the operation limit.
pub fn metered<T>(run: impl FnOnce() -> T) -> T {
    let allowed = OPERATION_LIMIT.get().saturating_sub(WORK.get()) / 4 + 1;
    regress::budget::set(allowed);
    let result = run();
    let left = regress::budget::left();
    // A step takes a few nanoseconds
    spend((allowed - left).saturating_mul(4));
    if left == 0 {
        spend(OPERATION_LIMIT.get());
    }
    regress::budget::set(u64::MAX);
    result
}

pub fn exceed(what: Exceeded) {
    EXCEEDED.set(Some(what));
    // Ends the slice, where the limit is noticed
    WORK.set(WORK.get().max(SLICE_WORK));
}

pub fn take_exceeded() -> Option<Exceeded> {
    EXCEEDED.take()
}

/// Allow this many live bytes. Allocations beyond it fail.
pub fn set_memory_limit(bytes: usize) {
    MEMORY_LIMIT.set(bytes);
    COLLECT_AT.set(MIN_COLLECT_BYTES.min(collect_limit()));
}

/// Above this many bytes after a collection a run ends in an orderly way. The rest is a reserve, because an
/// allocation that fails inside the VM crashes it.
fn collect_limit() -> usize {
    MEMORY_LIMIT.get() / 8 * 7
}

#[inline(always)]
pub fn collection_is_due() -> bool {
    memory::live() >= COLLECT_AT.get()
}

pub fn collection_done() {
    let live = memory::live();
    // Leaves room to grow before the next collection, so that a full heap does not collect all the time
    if live >= MEMORY_LIMIT.get() / 4 * 3 {
        exceed(Exceeded::Memory);
    }
    COLLECT_AT.set((live * 2).max(MIN_COLLECT_BYTES).min(collect_limit()));
}

/// The size of a buffer for `length` elements, or nothing if it is too large to have
pub fn buffer_size(length: usize, element_size: usize) -> Option<usize> {
    length.checked_mul(element_size).filter(|&bytes| bytes <= MAX_BUFFER_BYTES && has_memory(bytes))
}

/// Make room for a few more bytes in a text that may get much longer than what it is made of. False if there is none.
#[inline]
pub fn has_room(text: &mut String) -> bool {
    text.capacity() - text.len() >= TEXT_ROOM || grow(text)
}

#[cold]
fn grow(text: &mut String) -> bool {
    let more = text.len().max(64);
    // The text is copied when it is done, to two bytes per character at most
    if text.len() + more > crate::heap::MAX_STRING_LEN || !has_memory(more.saturating_mul(4)) {
        return false;
    }
    text.reserve_exact(more);
    true
}

/// Like `fits`, for a built-in that throws an error if not, before it changed anything. The call runs once more
/// after a collection, because garbage may be all that is in the way.
pub fn has_memory(bytes: usize) -> bool {
    let has = fits(bytes);
    if !has {
        IS_SHORT.set(true);
    }
    has
}

/// The arena can run out of descriptors or contiguous extents before the private heap reaches its limit.
#[cfg(feature = "parallel")]
pub fn request_collection() {
    IS_SHORT.set(true);
}

/// Whether a built-in ran short of memory since the last call of this
#[inline(always)]
pub fn take_shortage() -> bool {
    IS_SHORT.replace(false)
}

/// Whether a buffer of this size fits
pub fn fits(bytes: usize) -> bool {
    memory::live().saturating_add(bytes) < collect_limit()
}

#[cfg(target_arch = "wasm32")]
mod memory {
    use super::MEMORY_LIMIT;
    use core::cell::Cell;
    use std::alloc::{GlobalAlloc, Layout, System};

    thread_local! {
        static LIVE: Cell<usize> = const { Cell::new(0) };
        static FAILED: Cell<bool> = const { Cell::new(false) };
    }

    struct Counting;

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    #[inline]
    fn reserve(bytes: usize) -> bool {
        let live = LIVE.get().saturating_add(bytes);
        if live.saturating_add(super::external()) > MEMORY_LIMIT.get() {
            FAILED.set(true);
            return false;
        }
        LIVE.set(live);
        true
    }

    // SAFETY: every call is passed on to `System`, or refused with a null pointer.
    unsafe impl GlobalAlloc for Counting {
        #[inline]
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if !reserve(layout.size()) {
                return core::ptr::null_mut();
            }
            System.alloc(layout)
        }
        #[inline]
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            if !reserve(layout.size()) {
                return core::ptr::null_mut();
            }
            System.alloc_zeroed(layout)
        }
        #[inline]
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            LIVE.set(LIVE.get().wrapping_sub(layout.size()));
            System.dealloc(ptr, layout)
        }
        #[inline]
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            if !reserve(new_size.saturating_sub(layout.size())) {
                return core::ptr::null_mut();
            }
            let new = System.realloc(ptr, layout, new_size);
            LIVE.set(LIVE.get().wrapping_sub(layout.size().saturating_sub(new_size)));
            new
        }
    }

    #[inline(always)]
    pub fn live() -> usize {
        LIVE.get().saturating_add(super::external())
    }

    /// Overwrite freed memory with zeros, for snapshots.
    ///
    /// This walks the chunks of the standard library's allocator, dlmalloc: each has the size of a free chunk before
    /// it, then its own size with two flags in the low bits, then its data. A free chunk keeps up to six words of its
    /// own there. If the memory does not look like that, for example after an update of Rust, nothing is changed.
    pub fn clear_free_memory() {
        const HEADER: usize = 8;
        const FREE_HEADER: usize = 32;
        const PREVIOUS_IN_USE: usize = 1;
        const IN_USE: usize = 2;
        const FLAGS: usize = 7;
        extern "C" {
            /// Where the memory ends at the start, set by the linker. The allocator only uses what it adds.
            static __heap_end: u8;
        }
        let start = (&raw const __heap_end) as usize;
        let end = core::arch::wasm32::memory_size(0) * 65536;
        // SAFETY: all addresses are inside of the memory. Only what the walk found to be free is written.
        let walk = |visit: &dyn Fn(usize, usize)| -> bool {
            let mut at = start;
            let mut previous_in_use = true;
            while at + HEADER <= end {
                let head = unsafe { *((at + 4) as *const usize) };
                let size = head & !FLAGS;
                // Behind the last free chunk are some bytes that belong to no chunk. They have a size, but no flags.
                if head & FLAGS == 0 && !previous_in_use {
                    return at + size == end;
                }
                if size < 2 * HEADER || size > end - at || (head & PREVIOUS_IN_USE != 0) != previous_in_use {
                    return false;
                }
                previous_in_use = head & IN_USE != 0;
                if !previous_in_use {
                    visit(at, size);
                }
                at += size;
            }
            false
        };
        if walk(&|_, _| {}) {
            walk(&|at, size| unsafe {
                if size > FREE_HEADER {
                    core::ptr::write_bytes((at + FREE_HEADER) as *mut u8, 0, size - FREE_HEADER);
                }
            });
        }
    }

    pub fn allocation_failed() -> bool {
        FAILED.get()
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod memory {
    pub fn live() -> usize {
        0
    }
    pub fn allocation_failed() -> bool {
        false
    }
    pub fn clear_free_memory() {}
}

pub use memory::{allocation_failed, clear_free_memory, live};

#[cfg(target_arch = "wasm32")]
fn external() -> usize {
    #[cfg(feature = "parallel")]
    return crate::parallel::charged();
    #[cfg(not(feature = "parallel"))]
    0
}
