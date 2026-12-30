use crate::{Member, alive};
use std::collections::BTreeSet;
use std::ffi::{c_int, c_void};
use std::io;
use std::mem::{MaybeUninit, size_of};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

/// The processes whose group is `group` right now, zombies included.
pub fn members(group: i32) -> io::Result<Vec<Member>> {
    let mut capacity = 64;
    loop {
        let mut pids = vec![0 as libc::pid_t; capacity];
        let bytes = c_int::try_from(capacity * size_of::<libc::pid_t>()).map_err(|_| io::ErrorKind::OutOfMemory)?;
        clear_errno();
        // SAFETY: the buffer holds exactly `bytes` bytes of pid_t and outlives the call. Unlike
        // proc_listpids, this returns a count of PIDs.
        let written = unsafe { libc::proc_listpgrppids(group, pids.as_mut_ptr().cast::<c_void>(), bytes) };
        let error = io::Error::last_os_error();
        if written <= 0 {
            return match error.raw_os_error() {
                Some(0) | Some(libc::ESRCH) | None => Ok(Vec::new()),
                _ => Err(error),
            };
        }
        let count = usize::try_from(written).unwrap_or(0);
        if count >= capacity {
            capacity *= 2;
            continue;
        }
        let mut found = Vec::new();
        for pid in pids.into_iter().take(count).filter(|pid| *pid > 0) {
            if let Some(member) = inspect(pid)?.filter(|(_, pgid)| *pgid == group).map(|(member, _)| member) {
                found.push(member);
            }
        }
        return Ok(found);
    }
}

/// The full path of the program `pid` runs; none once it is gone.
pub fn executable(pid: i32) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer holds exactly the bytes it says and outlives the call, which writes at
    // most that many and returns how many it wrote.
    let written = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(written).ok().filter(|written| *written > 0)?);
    Some(std::path::PathBuf::from(std::ffi::OsString::from_vec(path)))
}

/// The process at the other end of the connected Unix socket `stream`, as the kernel records it.
pub fn peer(stream: &impl AsFd) -> io::Result<Option<Member>> {
    let mut pid: libc::pid_t = 0;
    let mut size = libc::socklen_t::try_from(size_of::<libc::pid_t>()).expect("pid_t fits in socklen_t");
    // SAFETY: getsockopt writes at most `size` bytes into the pid_t it is given.
    let result = unsafe {
        libc::getsockopt(
            stream.as_fd().as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast::<c_void>(),
            &mut size,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(inspect(pid)?.map(|(member, _)| member))
}

/// The bytes macOS charges the process `pid`, as [`footprint`] counts them; none once it is gone.
pub fn process_footprint(pid: i32) -> io::Result<Option<u64>> {
    let mut usage = MaybeUninit::<libc::rusage_info_v2>::zeroed();
    clear_errno();
    // SAFETY: RUSAGE_INFO_V2 writes exactly one rusage_info_v2 into the buffer it is given.
    let result = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, usage.as_mut_ptr().cast::<libc::rusage_info_t>()) };
    if result != 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) | Some(0) | None => Ok(None),
            _ => Err(error),
        };
    }
    // SAFETY: the kernel filled the whole structure.
    Ok(Some(unsafe { usage.assume_init() }.ri_phys_footprint))
}

/// Cumulative CPU nanoseconds charged to this exact process, or unknown if it exited or
/// its PID was reused. Failed measurements never stand for zero CPU.
pub fn cpu_time(member: &Member) -> io::Result<Option<u64>> {
    if !alive(member)? { return Ok(None); }
    let mut usage = MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: RUSAGE_INFO_V2 writes exactly the rusage_info_v2 buffer supplied here.
    let result = unsafe { libc::proc_pid_rusage(member.pid, libc::RUSAGE_INFO_V2, usage.as_mut_ptr().cast::<libc::rusage_info_t>()) };
    if result != 0 { return Err(io::Error::last_os_error()); }
    // SAFETY: the kernel filled the whole structure on success.
    let usage = unsafe { usage.assume_init() };
    Ok(alive(member)?.then_some(usage.ri_user_time.saturating_add(usage.ri_system_time)))
}

pub(crate) fn parent_pid(pid: i32) -> io::Result<Option<i32>> {
    let Some(info) = bsd_info(pid)? else { return Ok(None) };
    Ok(Some(i32::try_from(info.pbi_ppid).map_err(|_| io::ErrorKind::InvalidData)?))
}

pub(crate) fn lineage(pid: i32) -> io::Result<Option<(i32, i32)>> {
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = c_int::try_from(size_of::<libc::proc_bsdinfo>()).expect("proc_bsdinfo fits in c_int");
    clear_errno();
    // SAFETY: the buffer is a zeroed proc_bsdinfo of `size` bytes, the flavor's exact layout.
    let written = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast::<c_void>(), size) };
    if written != size {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) | Some(libc::EPERM) | Some(0) | None => Ok(None),
            _ => Err(error),
        };
    }
    // SAFETY: the kernel filled all `size` bytes.
    let info = unsafe { info.assume_init() };
    let parent = i32::try_from(info.pbi_ppid).map_err(|_| io::ErrorKind::InvalidData)?;
    let group = i32::try_from(info.pbi_pgid).map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(Some((parent, group)))
}

/// The arguments of `pid`: `KERN_PROCARGS2` is `argc`, the executable path and its padding of
/// NULs, then `argc` NUL-terminated arguments and the environment.
pub(crate) fn arguments(pid: i32) -> io::Result<Vec<String>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut maximum: c_int = 0;
    let mut maximum_size = size_of::<c_int>();
    let mut argmax = [libc::CTL_KERN, libc::KERN_ARGMAX];
    // SAFETY: `maximum` is a c_int and `maximum_size` its size.
    if unsafe { libc::sysctl(argmax.as_mut_ptr(), 2, (&raw mut maximum).cast::<c_void>(), &mut maximum_size, std::ptr::null_mut(), 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buffer = vec![0u8; usize::try_from(maximum).map_err(|_| io::ErrorKind::InvalidData)?];
    let mut size = buffer.len();
    // SAFETY: the buffer holds `size` bytes and the kernel writes at most that many.
    if unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buffer.as_mut_ptr().cast::<c_void>(), &mut size, std::ptr::null_mut(), 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    buffer.truncate(size);
    parse_arguments(&buffer).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn parse_arguments(buffer: &[u8]) -> Option<Vec<String>> {
    let count = usize::try_from(i32::from_ne_bytes(buffer.get(..size_of::<c_int>())?.try_into().ok()?)).ok()?;
    let rest = &buffer[size_of::<c_int>()..];
    let path_end = rest.iter().position(|byte| *byte == 0)?;
    let start = path_end + rest[path_end..].iter().position(|byte| *byte != 0)?;
    let argv: Vec<String> = rest[start..].split(|byte| *byte == 0).take(count).map(|arg| String::from_utf8_lossy(arg).into_owned()).collect();
    (argv.len() == count).then_some(argv)
}

/// `struct proc_fileinfo` of `<sys/proc_info.h>`, which `libc` does not define.
#[repr(C)]
struct FileInfo {
    _open_flags: u32,
    _status: u32,
    _offset: libc::off_t,
    _kind: i32,
    _guard_flags: u32,
}

/// `struct vnode_fdinfo`: what `PROC_PIDFDVNODEINFO` writes for a descriptor of a file.
#[repr(C)]
struct VnodeDescriptor {
    _file: FileInfo,
    vnode: libc::vnode_info,
}

#[repr(C)]
struct VnodePathDescriptor {
    _file: FileInfo,
    vnode: libc::vnode_info_path,
}

/// The regular file a command writes to stdout, as the kernel sees it. This does not open or
/// walk the path: output in a protected folder must not itself trigger a privacy dialog.
pub fn stdout_file(member: &Member) -> io::Result<Option<(std::path::PathBuf, u64)>> {
    if !alive(member)? { return Ok(None); }
    let mut info = MaybeUninit::<VnodePathDescriptor>::zeroed();
    let size = c_int::try_from(size_of::<VnodePathDescriptor>()).expect("vnode path descriptor fits");
    // SAFETY: flavor 2 (PROC_PIDFDVNODEPATHINFO) writes this exact structure for stdout (fd 1).
    let written = unsafe { libc::proc_pidfdinfo(member.pid, 1, 2, info.as_mut_ptr().cast::<c_void>(), size) };
    if written != size { return Ok(None); }
    // SAFETY: a complete structure was written on success.
    let info = unsafe { info.assume_init() };
    let path: Vec<u8> = info.vnode.vip_path.into_iter().flatten().take_while(|byte| *byte != 0).map(|byte| byte as u8).collect();
    use std::os::unix::ffi::OsStringExt;
    let path = std::path::PathBuf::from(std::ffi::OsString::from_vec(path));
    let bytes = info.vnode.vip_vi.vi_stat.vst_size;
    Ok(alive(member)?.then_some((path, u64::try_from(bytes).unwrap_or_default())))
}

const PROC_PIDFDVNODEINFO: c_int = 1;

pub(crate) fn opens_file(pid: i32, device: u64, inode: u64) -> io::Result<bool> {
    Ok(descriptors(pid)?.into_iter().any(|fd| opens(pid, fd, device, inode)))
}

/// Whether `pid` is a child this process is still starting: forked, with a copy of every descriptor
/// this process had open, and not yet the program it was started for. Its `exec` closes the copies.
pub fn starting(pid: i32) -> io::Result<bool> {
    let me = i32::try_from(std::process::id()).map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(bsd_info(pid)?.is_some_and(|info| i32::try_from(info.pbi_ppid) == Ok(me) && info.pbi_flags & PROC_FLAG_EXEC == 0))
}

/// Blocks until none of `children` is [`starting`] any more: each runs its program or exited.
pub fn wait_started(children: &[Member]) -> io::Result<()> {
    let mut starts = Exits::noting(libc::NOTE_EXEC | libc::NOTE_EXIT)?;
    for child in children {
        starts.watch(child)?;
        if !starting(child.pid)? {
            starts.pending.remove(&child.pid);
        }
    }
    starts.wait()
}

/// `PROC_FLAG_EXEC` of `<sys/proc_info.h>`, which `libc` does not define.
const PROC_FLAG_EXEC: u32 = 0x4000;

pub(crate) fn all_pids() -> io::Result<Vec<i32>> {
    let mut capacity = 1024;
    loop {
        let mut pids = vec![0 as libc::pid_t; capacity];
        let bytes = c_int::try_from(capacity * size_of::<libc::pid_t>()).map_err(|_| io::ErrorKind::OutOfMemory)?;
        // SAFETY: the buffer holds exactly `bytes` bytes of pid_t and outlives the call; the
        // result is a count of PIDs.
        let written = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
        if written < 0 {
            return Err(io::Error::last_os_error());
        }
        let count = usize::try_from(written).unwrap_or(0);
        if count >= capacity {
            capacity *= 2;
            continue;
        }
        return Ok(pids.into_iter().take(count).filter(|pid| *pid > 0).collect());
    }
}

/// The descriptors of `pid` that name a file; none for a process that is gone or not this user's.
fn descriptors(pid: i32) -> io::Result<Vec<i32>> {
    let entry = size_of::<libc::proc_fdinfo>();
    let mut capacity = 64;
    loop {
        let mut entries = vec![libc::proc_fdinfo { proc_fd: 0, proc_fdtype: 0 }; capacity];
        let bytes = c_int::try_from(capacity * entry).map_err(|_| io::ErrorKind::OutOfMemory)?;
        clear_errno();
        // SAFETY: the buffer holds exactly `bytes` bytes of proc_fdinfo and outlives the call; the
        // result is the number of bytes written.
        let written = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, entries.as_mut_ptr().cast::<c_void>(), bytes) };
        if written <= 0 {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(0) | Some(libc::ESRCH) | Some(libc::EPERM) | None => Ok(Vec::new()),
                _ => Err(error),
            };
        }
        let count = usize::try_from(written).unwrap_or(0) / entry;
        if count >= capacity {
            capacity *= 2;
            continue;
        }
        return Ok(entries
            .into_iter()
            .take(count)
            .filter(|entry| entry.proc_fdtype == libc::PROX_FDTYPE_VNODE as u32)
            .map(|entry| entry.proc_fd)
            .collect());
    }
}

fn opens(pid: i32, fd: i32, device: u64, inode: u64) -> bool {
    let mut info = MaybeUninit::<VnodeDescriptor>::zeroed();
    let size = c_int::try_from(size_of::<VnodeDescriptor>()).expect("vnode_fdinfo fits in c_int");
    // SAFETY: the buffer is a zeroed vnode_fdinfo of `size` bytes, the flavor's exact layout.
    let written = unsafe { libc::proc_pidfdinfo(pid, fd, PROC_PIDFDVNODEINFO, info.as_mut_ptr().cast::<c_void>(), size) };
    if written != size {
        return false;
    }
    // SAFETY: the kernel filled all `size` bytes.
    let info = unsafe { info.assume_init() };
    u64::from(info.vnode.vi_stat.vst_dev) == device && info.vnode.vi_stat.vst_ino == inode
}

pub(crate) fn inspect(pid: i32) -> io::Result<Option<(Member, i32)>> {
    let Some(info) = bsd_info(pid)? else { return Ok(None) };
    let pgid = i32::try_from(info.pbi_pgid).map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(Some((
        Member { pid, started: (info.pbi_start_tvsec, info.pbi_start_tvusec), zombie: info.pbi_status == libc::SZOMB },
        pgid,
    )))
}

fn bsd_info(pid: i32) -> io::Result<Option<libc::proc_bsdinfo>> {
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = c_int::try_from(size_of::<libc::proc_bsdinfo>()).expect("proc_bsdinfo fits in c_int");
    clear_errno();
    // SAFETY: the buffer is a zeroed proc_bsdinfo of `size` bytes, the flavor's exact layout.
    let written = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast::<c_void>(), size) };
    if written != size {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ESRCH) | Some(0) | None => Ok(None),
            _ => Err(error),
        };
    }
    // SAFETY: the kernel filled all `size` bytes.
    Ok(Some(unsafe { info.assume_init() }))
}

fn clear_errno() {
    // SAFETY: __error returns this thread's errno slot.
    unsafe { *libc::__error() = 0 };
}

/// The birth recorded on disk: macOS counts a start from the epoch, so the moment alone names it.
pub(crate) fn birth(member: &Member) -> u64 {
    member.started.0.saturating_mul(1_000_000).saturating_add(member.started.1)
}

/// The kernel's word that processes exited, without reaping any of them.
pub struct Exits {
    queue: OwnedFd,
    pending: BTreeSet<i32>,
    notes: u32,
}

impl Exits {
    pub fn new() -> io::Result<Self> {
        Self::noting(libc::NOTE_EXIT)
    }

    fn noting(notes: u32) -> io::Result<Self> {
        // SAFETY: kqueue takes no arguments; a non-negative result is a new descriptor we own.
        let queue = unsafe { libc::kqueue() };
        if queue < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `queue` is a fresh descriptor owned by nothing else.
        let queue = unsafe { OwnedFd::from_raw_fd(queue) };
        Ok(Self { queue, pending: BTreeSet::new(), notes })
    }

    /// Waits for `member`'s exit unless it is already gone or is no longer that process.
    pub fn watch(&mut self, member: &Member) -> io::Result<()> {
        let change = event(member.pid, libc::EV_ADD | libc::EV_ONESHOT, self.notes);
        // SAFETY: one change from a valid kevent, no event list.
        let result = unsafe { libc::kevent(self.queue.as_raw_fd(), &change, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
        if result < 0 {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(libc::ESRCH) { Ok(()) } else { Err(error) };
        }
        if alive(member)? {
            self.pending.insert(member.pid);
        }
        Ok(())
    }

    /// Blocks until every watched process has exited.
    pub fn wait(&mut self) -> io::Result<()> {
        self.wait_until(None).map(|_| ())
    }

    /// Waits at most `timeout` for the watched exits. A timeout preserves outstanding watches.
    pub fn wait_for(&mut self, timeout: Duration) -> io::Result<bool> {
        let deadline = Instant::now().checked_add(timeout).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "process exit deadline overflow"))?;
        self.wait_until(Some(deadline))
    }

    fn wait_until(&mut self, deadline: Option<Instant>) -> io::Result<bool> {
        while !self.pending.is_empty() {
            let mut fired = event(0, 0, 0);
            let timeout = deadline.map(|deadline| {
                let left = deadline.saturating_duration_since(Instant::now());
                libc::timespec { tv_sec: left.as_secs().try_into().unwrap_or(libc::time_t::MAX), tv_nsec: left.subsec_nanos().into() }
            });
            let timeout = timeout.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
            // SAFETY: room for one event; the optional relative timeout outlives this call.
            let result = unsafe { libc::kevent(self.queue.as_raw_fd(), std::ptr::null(), 0, &mut fired, 1, timeout) };
            if result < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if result == 0 {
                if deadline.is_some() { return Ok(false); }
                continue;
            }
            if result == 1 {
                self.pending.remove(&i32::try_from(fired.ident).unwrap_or(-1));
            }
        }
        Ok(true)
    }
}

fn event(pid: i32, flags: u16, notes: u32) -> libc::kevent {
    libc::kevent {
        ident: usize::try_from(pid).unwrap_or(0),
        filter: libc::EVFILT_PROC,
        flags,
        fflags: notes,
        data: 0,
        udata: std::ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_skip_the_executable_path_and_its_padding_and_stop_before_the_environment() {
        let mut buffer = 2i32.to_ne_bytes().to_vec();
        buffer.extend_from_slice(b"/bin/sh\0\0\0sh -c\0-c\0HOME=/x\0");
        assert_eq!(parse_arguments(&buffer), Some(vec!["sh -c".into(), "-c".into()]));
        assert_eq!(parse_arguments(&buffer[..10]), None, "cut short");
    }
}
