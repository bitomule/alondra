//! Whether a process of a scenario still waits for a core: on a loaded Mac a host's relay, or a
//! thread of the daemon, can wait long to run, moving nothing the virtual clock counts, and is
//! slow, not stuck. A process stuck for good waits on something else, or is stopped.

/// How many threads of the process `pid` run or are ready to run and wait for a core; none once it
/// is gone, or when its threads cannot be read.
#[cfg(target_os = "macos")]
pub fn runnable_threads(pid: u32) -> usize {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    let Ok(pid) = libc::c_int::try_from(pid) else { return 0 };
    // SAFETY: proc_pidinfo writes at most `size` bytes into the record it is given.
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTASKINFO, 0, info.as_mut_ptr().cast(), size) };
    if read != size {
        return 0;
    }
    // SAFETY: a read of the whole record initialized it.
    usize::try_from(unsafe { info.assume_init() }.pti_numrunning).unwrap_or(0)
}

#[cfg(not(target_os = "macos"))]
pub fn runnable_threads(pid: u32) -> usize {
    let Ok(threads) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return 0 };
    threads
        .filter_map(Result::ok)
        .filter_map(|thread| std::fs::read_to_string(thread.path().join("stat")).ok())
        .filter(|stat| stat.rsplit_once(") ").is_some_and(|(_, fields)| fields.starts_with('R')))
        .count()
}

/// The most a wait for calm stretches its patience on a loaded Mac, as a multiple of the base one.
const MOST_STRETCH: f64 = 6.0;

/// How many threads per core the Mac has ready to run, from the last minute's load average: 1 or
/// less when it has cores to spare, and 0 when the load cannot be read.
pub fn load_per_core() -> f64 {
    let mut load = [0.0_f64; 1];
    // SAFETY: getloadavg writes at most the one sample asked for into `load`.
    let read = unsafe { libc::getloadavg(load.as_mut_ptr(), 1) };
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    if read < 1 { 0.0 } else { load[0] / cores as f64 }
}

/// Real time a wait for calm lasts with nothing moving, on a Mac whose load is `per_core` threads
/// per core: the `base` patience while it has cores to spare, and as many times it as the threads
/// that wait for each core, up to six times. A host's process the kernel has not run yet moves
/// nothing the clock counts nor shows as running when looked at, so on a Mac loaded ten times over
/// a fixed limit calls a slow start a hang; the load says how slow is slow.
pub fn patience_under(base: std::time::Duration, per_core: f64) -> std::time::Duration {
    let stretch = if per_core.is_finite() { per_core.clamp(1.0, MOST_STRETCH) } else { 1.0 };
    base.mul_f64(stretch)
}
