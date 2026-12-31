// implements: daemon-memory
//! The memory this process takes: what macOS charges it, and how its allocator splits that.
use std::io;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnMemory {
    /// What macOS charges the process (the Memory column of Activity Monitor), compressed and
    /// swapped pages included.
    pub charged: u64,
    /// The most it has been charged since it started.
    pub peak: u64,
    /// The bytes the program holds allocated.
    pub in_use: u64,
}

#[cfg(target_os = "macos")]
pub fn read() -> io::Result<OwnMemory> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: RUSAGE_INFO_V4 writes exactly one rusage_info_v4 into the buffer it is given.
    let result = unsafe { libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, usage.as_mut_ptr().cast::<libc::rusage_info_t>()) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the kernel filled the whole structure.
    let usage = unsafe { usage.assume_init() };
    let mut blocks = std::mem::MaybeUninit::<libc::malloc_statistics_t>::zeroed();
    // SAFETY: a null zone asks for the sum of every zone, written into the structure given.
    unsafe { libc::malloc_zone_statistics(std::ptr::null_mut(), blocks.as_mut_ptr()) };
    // SAFETY: an all-zero malloc_statistics_t is valid, and the call only fills it in.
    let blocks = unsafe { blocks.assume_init() };
    Ok(OwnMemory { charged: usage.ri_phys_footprint, peak: usage.ri_lifetime_max_phys_footprint, in_use: blocks.size_in_use as u64 })
}

#[cfg(target_os = "linux")]
pub fn read() -> io::Result<OwnMemory> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let bytes = |name: &str| status.lines()
        .find_map(|line| line.strip_prefix(name)?.split_ascii_whitespace().next()?.parse::<u64>().ok())
        .map_or(0, |kilobytes| kilobytes.saturating_mul(1024));
    let charged = bytes("VmRSS:").saturating_add(bytes("VmSwap:"));
    // SAFETY: mallinfo2 only reads the allocator's own counters.
    let blocks = unsafe { libc::mallinfo2() };
    // The kernel updates `VmHWM` late, so a peak already seen is kept.
    static PEAK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seen = bytes("VmHWM:").max(charged);
    let peak = PEAK.fetch_max(seen, std::sync::atomic::Ordering::Relaxed).max(seen);
    Ok(OwnMemory { charged, peak, in_use: (blocks.uordblks + blocks.hblkhd) as u64 })
}

#[cfg(test)]
mod tests {
    // spec: daemon-memory/hourly-line/the-memory-it-gives-is-the-one-macos-charges-the-process
    #[test]
    fn what_the_process_allocates_and_frees_shows_in_its_memory() {
        const HELD: u64 = 64 * 1024 * 1024;
        let before = super::read().unwrap();
        let held = std::hint::black_box(vec![1u8; HELD as usize]);

        let holding = super::read().unwrap();
        drop(held);
        let after = super::read().unwrap();

        assert!(holding.in_use >= before.in_use + HELD * 9 / 10, "{before:?} then {holding:?}");
        assert!(holding.charged >= HELD, "{holding:?}");
        assert!(after.in_use <= holding.in_use - HELD * 9 / 10, "{holding:?} then {after:?}");
        assert!(after.peak >= holding.charged, "{holding:?} then {after:?}");
    }
}
