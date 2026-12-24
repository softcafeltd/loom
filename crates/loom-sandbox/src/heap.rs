#![expect(
    unsafe_code,
    reason = "GlobalAlloc is an unsafe trait, and only an allocator can limit memory without new dependencies"
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

pub(crate) const OUT_OF_MEMORY: i32 = 86;

const UNLIMITED: isize = isize::MAX;

static LIMIT: AtomicIsize = AtomicIsize::new(UNLIMITED);
static USED: AtomicIsize = AtomicIsize::new(0);

/// The system's allocator, which ends the process once it holds more than
/// [`limit_memory`] allows. Without a limit it only passes calls on.
#[derive(Debug)]
pub struct Heap;

pub(crate) fn limit_memory(bytes: usize) {
    USED.store(0, Ordering::Relaxed);
    LIMIT.store(counted(bytes), Ordering::Relaxed);
}

/// The bytes held since the limit was set.
pub fn used_memory() -> usize {
    usize::try_from(USED.load(Ordering::Relaxed)).unwrap_or(0)
}

fn counted(bytes: usize) -> isize {
    isize::try_from(bytes).unwrap_or(isize::MAX)
}

fn take(bytes: usize) {
    let limit = LIMIT.load(Ordering::Relaxed);
    if limit == UNLIMITED {
        return;
    }
    let bytes = counted(bytes);
    if bytes > limit.saturating_sub(USED.load(Ordering::Relaxed)) {
        LIMIT.store(UNLIMITED, Ordering::Relaxed);
        std::process::exit(OUT_OF_MEMORY);
    }
    USED.fetch_add(bytes, Ordering::Relaxed);
}

fn give_back(bytes: usize) {
    if LIMIT.load(Ordering::Relaxed) != UNLIMITED {
        USED.fetch_sub(counted(bytes), Ordering::Relaxed);
    }
}

// SAFETY: every call goes to `System` with the arguments it came with, so
// `System` upholds the contract; the counting beside it touches no memory.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        take(layout.size());
        // SAFETY: the caller's guarantees are passed on unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        take(layout.size());
        // SAFETY: the caller's guarantees are passed on unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: the caller's guarantees are passed on unchanged.
        unsafe { System.dealloc(block, layout) };
        give_back(layout.size());
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        take(new_size);
        // SAFETY: the caller's guarantees are passed on unchanged.
        let moved = unsafe { System.realloc(block, layout, new_size) };
        give_back(layout.size());
        moved
    }
}
