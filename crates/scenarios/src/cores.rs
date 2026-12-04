//! Whether a process of a scenario still moves: on a loaded Mac a host's relay, or a thread of the
//! daemon, can wait long for a core, or for the disk, moving nothing the virtual clock counts, and
//! is slow, not stuck. A process stuck for good waits on something else, or is stopped: it runs no
//! thread, waits on none for the disk and uses no processor time.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// How many threads of the process `pid` run or are ready to run and wait for a core; none once it
/// is gone, or when its threads cannot be read.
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

/// What a thread of a process does, as the kernel names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadState {
    Running,
    Stopped,
    /// Asleep until something wakes it: a lock, a condition, a socket with nothing to read.
    Waiting,
    /// Asleep in the kernel until it finishes, as a thread waits for the disk.
    Uninterruptible,
    Halted,
    Unknown,
}

impl ThreadState {
    /// The thread uses a core, or waits for one, or waits for the disk: it moves, however slowly.
    pub fn moves(self) -> bool {
        matches!(self, ThreadState::Running | ThreadState::Uninterruptible)
    }
}

/// One thread of a process at the instant it was read.
#[derive(Clone, Debug)]
pub struct Thread {
    pub name: String,
    pub state: ThreadState,
    /// Nanoseconds of processor time the thread has used.
    pub cpu_nanos: u64,
}

impl std::fmt::Display for Thread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = if self.name.is_empty() { "unnamed" } else { &self.name };
        write!(f, "{name} ({:?}, {} ms of processor)", self.state, self.cpu_nanos / 1_000_000)
    }
}

/// The part of `struct proc_threadinfo` (`<sys/proc_info.h>`) that is read: the layout is the
/// kernel's, fixed.
#[repr(C)]
struct ThreadInfo {
    user_time: u64,
    system_time: u64,
    cpu_usage: i32,
    policy: i32,
    run_state: i32,
    flags: i32,
    sleep_time: i32,
    current_priority: i32,
    priority: i32,
    max_priority: i32,
    name: [libc::c_char; 64],
}

const PROC_PIDTHREADID64INFO: libc::c_int = 15;
const PROC_PIDLISTTHREADIDS: libc::c_int = 28;

/// The nanoseconds the kernel's time ticks stand for.
fn nanos(ticks: u64) -> u64 {
    let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
    // SAFETY: mach_timebase_info fills the record it is given.
    if unsafe { libc::mach_timebase_info(&raw mut base) } != 0 || base.denom == 0 {
        return ticks;
    }
    u64::try_from(u128::from(ticks) * u128::from(base.numer) / u128::from(base.denom)).unwrap_or(u64::MAX)
}

/// The threads of the process `pid` now; none once it is gone, or when they cannot be read.
pub fn threads(pid: u32) -> Vec<Thread> {
    let Ok(pid) = libc::c_int::try_from(pid) else { return Vec::new() };
    let mut ids = vec![0u64; 1024];
    let capacity = libc::c_int::try_from(ids.len() * size_of::<u64>()).unwrap_or(libc::c_int::MAX);
    // SAFETY: proc_pidinfo writes at most `capacity` bytes into the buffer it is given.
    let read = unsafe { libc::proc_pidinfo(pid, PROC_PIDLISTTHREADIDS, 0, ids.as_mut_ptr().cast(), capacity) };
    let count = usize::try_from(read).unwrap_or(0) / size_of::<u64>();
    ids.truncate(count);
    ids.into_iter()
        .filter_map(|id| {
            let mut info = std::mem::MaybeUninit::<ThreadInfo>::zeroed();
            let size = libc::c_int::try_from(size_of::<ThreadInfo>()).ok()?;
            // SAFETY: proc_pidinfo writes at most `size` bytes into the record it is given.
            let read = unsafe { libc::proc_pidinfo(pid, PROC_PIDTHREADID64INFO, id, info.as_mut_ptr().cast(), size) };
            if read != size {
                return None;
            }
            // SAFETY: a read of the whole record initialized it.
            let info = unsafe { info.assume_init() };
            let name = info.name.iter().take_while(|byte| **byte != 0).map(|byte| *byte as u8 as char).collect();
            let state = match info.run_state {
                1 => ThreadState::Running,
                2 => ThreadState::Stopped,
                3 => ThreadState::Waiting,
                4 => ThreadState::Uninterruptible,
                5 => ThreadState::Halted,
                _ => ThreadState::Unknown,
            };
            Some(Thread { name, state, cpu_nanos: nanos(info.user_time.saturating_add(info.system_time)) })
        })
        .collect()
}

/// How many threads of the process `pid` run, wait for a core or wait for the disk: what a loaded
/// Mac holds back without the daemon being stuck.
pub fn busy_threads(pid: u32) -> usize {
    threads(pid).iter().filter(|thread| thread.state.moves()).count()
}

/// The nanoseconds of processor time the whole process `pid` has used; zero once it is gone.
pub fn cpu_nanos(pid: u32) -> u64 {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    let Ok(pid) = libc::c_int::try_from(pid) else { return 0 };
    // SAFETY: proc_pidinfo writes at most `size` bytes into the record it is given.
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTASKINFO, 0, info.as_mut_ptr().cast(), size) };
    if read != size {
        return 0;
    }
    // SAFETY: a read of the whole record initialized it.
    let info = unsafe { info.assume_init() };
    nanos(info.pti_total_user.saturating_add(info.pti_total_system))
}

/// Processor time a process uses between two looks that makes it a process that computes: an idle
/// one uses a few milliseconds in a whole patience.
pub const COMPUTING: std::time::Duration = std::time::Duration::from_millis(100);

type CpuReader = Arc<dyn Fn(u32) -> u64 + Send + Sync>;

/// Whether the processes of a scenario use processor time between one look and the next, which a
/// thread that computes slowly on a loaded Mac does without ever waiting for a core when looked at.
pub struct Computing {
    read: Mutex<CpuReader>,
    seen: Mutex<BTreeMap<u32, u64>>,
}

impl Default for Computing {
    fn default() -> Self {
        Self { read: Mutex::new(Arc::new(cpu_nanos)), seen: Mutex::default() }
    }
}

impl Computing {
    /// Reads the processor time of a process with `read` instead of asking the kernel: how a test
    /// plays a process that computes or does not.
    pub fn read_with(&self, read: impl Fn(u32) -> u64 + Send + Sync + 'static) {
        *self.read.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(read);
    }

    /// The look the next [`Computing::moved`] compares with: the processor time of each of `pids`
    /// now.
    pub fn mark(&self, pids: &[u32]) {
        let read = self.read.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut seen = self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        seen.clear();
        for pid in pids {
            seen.insert(*pid, read(*pid));
        }
    }

    /// Whether any of `pids` used [`COMPUTING`] of processor time since the last look at it; a
    /// process not seen before has just started, which is moving too. This look is the next one's
    /// start.
    pub fn moved(&self, pids: &[u32]) -> bool {
        let read = self.read.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut seen = self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut moved = false;
        for pid in pids {
            let now = read(*pid);
            let before = seen.insert(*pid, now);
            moved |= before.is_none_or(|before| now.saturating_sub(before) >= COMPUTING.as_nanos() as u64);
        }
        moved
    }
}
