// implements: daemon-memory
// implements: finished-work/index
//! The bytes the process keeps allocated and the bytes it has allocated in all, counted by its
//! allocator. The checks run on one thread, so nothing else allocates while one measures.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};

static LIVE: AtomicI64 = AtomicI64::new(0);
static ALLOCATED: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicI64 = AtomicI64::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            grew(layout.size());
        }
        pointer
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        if !pointer.is_null() {
            grew(layout.size());
        }
        pointer
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as i64, Relaxed);
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let moved = unsafe { System.realloc(pointer, layout, size) };
        if !moved.is_null() {
            LIVE.fetch_sub(layout.size() as i64, Relaxed);
            grew(size);
        }
        moved
    }
}

fn grew(bytes: usize) {
    let live = LIVE.fetch_add(bytes as i64, Relaxed) + bytes as i64;
    PEAK.fetch_max(live, Relaxed);
    ALLOCATED.fetch_add(bytes as u64, Relaxed);
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The bytes the process keeps allocated.
pub fn live() -> i64 {
    LIVE.load(Relaxed)
}

/// The bytes the process has allocated since it started, freed or not.
pub fn allocated() -> u64 {
    ALLOCATED.load(Relaxed)
}

/// The bytes `work` allocates, freed or not, and what it returns.
pub fn allocated_by<T>(work: impl FnOnce() -> T) -> (T, u64) {
    let before = allocated();
    let value = work();
    (value, allocated() - before)
}

/// The bytes `work` leaves allocated more than before it, and what it returns.
pub fn kept_by<T>(work: impl FnOnce() -> T) -> (T, i64) {
    let before = live();
    let value = work();
    (value, live() - before)
}

/// The most bytes `work` has allocated at once above those kept before it, and what it returns.
pub fn peak_of<T>(work: impl FnOnce() -> T) -> (T, i64) {
    let before = live();
    PEAK.store(before, Relaxed);
    let value = work();
    (value, PEAK.load(Relaxed) - before)
}
