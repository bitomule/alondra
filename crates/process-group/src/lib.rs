//! What a supervisor that owns a process group needs from macOS and cannot ask for in safe Rust:
//! who is still in the group, which process is at the other end of a Unix socket, and a wait for
//! processes to exit that reaps nothing. The supervisor decides; this only asks.
#![deny(unsafe_op_in_unsafe_fn)]
pub mod owner;
#[cfg(test)]
#[path = "../../test_support.rs"]
mod test_support;

use std::collections::BTreeSet;
use std::ffi::{c_int, c_void};
use std::io;
use std::mem::{MaybeUninit, size_of};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

const TREE_ROUNDS: usize = 8;

/// One process of a group, named by its PID and the moment it started: a PID alone can be reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Member {
    pub pid: i32,
    pub started: (u64, u64),
    pub zombie: bool,
}

impl std::fmt::Display for Member {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pid {} started {}.{:06}", self.pid, self.started.0, self.started.1)
    }
}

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

/// The process `pid` names right now, with the moment it started; none once it is gone.
pub fn process(pid: i32) -> io::Result<Option<Member>> {
    Ok(inspect(pid)?.map(|(member, _)| member))
}

/// The parent of the process `pid` names right now.
pub fn parent(pid: i32) -> io::Result<Option<Member>> {
    match parent_pid(pid)? {
        Some(parent) => process(parent),
        None => Ok(None),
    }
}

fn parent_pid(pid: i32) -> io::Result<Option<i32>> {
    let Some(info) = bsd_info(pid)? else { return Ok(None) };
    Ok(Some(i32::try_from(info.pbi_ppid).map_err(|_| io::ErrorKind::InvalidData)?))
}

/// Whether `member` is still that same process and has not exited.
pub fn alive(member: &Member) -> io::Result<bool> {
    Ok(inspect(member.pid)?.is_some_and(|(now, _)| now.started == member.started && !now.zombie))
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

/// The bytes the live processes of `group` hold, as macOS charges them (`ri_phys_footprint`, the
/// Memory column of Activity Monitor): unlike the resident size it keeps counting pages compressed
/// or swapped out. Processes that moved to a group of their own are not counted.
pub fn footprint(group: i32) -> io::Result<u64> {
    summed_footprint(members(group)?, process_footprint)
}

fn summed_footprint(members: Vec<Member>, read: impl Fn(i32) -> io::Result<Option<u64>>) -> io::Result<u64> {
    let mut total = 0;
    for member in members.into_iter().filter(|member| !member.zombie) {
        total += read(member.pid)?.unwrap_or(0);
    }
    Ok(total)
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

/// The group the process `pid` names belongs to right now; none once it is gone.
pub fn group(pid: i32) -> io::Result<Option<i32>> {
    Ok(inspect(pid)?.map(|(_, group)| group))
}

/// One row of the process table: who started it, its group and its arguments as the kernel holds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub pid: i32,
    pub parent: i32,
    pub group: i32,
    /// Empty when the kernel does not show them to this user.
    pub argv: Vec<String>,
}

/// Every process this user may inspect right now, from `proc_listallpids`, `PROC_PIDTBSDINFO` and
/// `KERN_PROCARGS2`.
pub fn table() -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for pid in all_pids()? {
        if let Some((parent, group)) = lineage(pid)? {
            entries.push(Entry { pid, parent, group, argv: arguments(pid).unwrap_or_default() });
        }
    }
    Ok(entries)
}

/// The command lines of the live `members` that lead a process group other than `group`: what a
/// provider's host runs as commands of their own, each in a group it made for it.
pub fn commands_outside(group: i32, members: &[Member]) -> io::Result<Vec<String>> {
    let live: BTreeSet<i32> = members.iter().filter(|member| !member.zombie).map(|member| member.pid).collect();
    Ok(table()?
        .into_iter()
        .filter(|entry| live.contains(&entry.pid) && entry.group == entry.pid && entry.group != group)
        .map(|entry| if entry.argv.is_empty() { format!("process {}", entry.pid) } else { entry.argv.join(" ") })
        .collect())
}

/// The processes under `root` right now, by parentage and whatever their group: a command its
/// parent moved to a group of its own is one of them. `root` is not.
pub fn tree(root: i32) -> io::Result<Vec<Member>> {
    under(&BTreeSet::from([root]))
}

fn under(roots: &BTreeSet<i32>) -> io::Result<Vec<Member>> {
    let mut parents = Vec::new();
    for pid in all_pids()? {
        if let Some((parent, _)) = lineage(pid)? {
            parents.push((pid, parent));
        }
    }
    let mut found = roots.clone();
    loop {
        let children: Vec<i32> = parents.iter().filter(|(pid, parent)| found.contains(parent) && !found.contains(pid)).map(|(pid, _)| *pid).collect();
        if children.is_empty() {
            break;
        }
        found.extend(children);
    }
    let mut members = Vec::new();
    for pid in found.difference(roots) {
        members.extend(process(*pid)?);
    }
    Ok(members)
}

/// Ends `members` and what they start meanwhile: SIGTERM, then SIGKILL for what outlasts `grace`,
/// round after round until none is left. A PID that names another process by now is left alone.
pub fn end_tree(members: &[Member], grace: Duration) -> io::Result<()> {
    let mut members = members.to_vec();
    for _ in 0..TREE_ROUNDS {
        let live = with_children(&members)?;
        if live.is_empty() {
            return Ok(());
        }
        let mut exits = Exits::new()?;
        for member in &live {
            exits.watch(member)?;
        }
        send(&live, libc::SIGTERM)?;
        if !exits.wait_for(grace)? {
            send(&live, libc::SIGKILL)?;
            exits.wait_for(grace)?;
        }
        members = live;
    }
    let left = with_children(&members)?;
    if left.is_empty() {
        return Ok(());
    }
    let names = left.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
    Err(io::Error::other(format!("{names} still run after {TREE_ROUNDS} rounds")))
}

fn with_children(members: &[Member]) -> io::Result<Vec<Member>> {
    let mut live = BTreeSet::new();
    for member in members {
        if alive(member)? {
            live.insert(*member);
        }
    }
    let pids = live.iter().map(|member| member.pid).collect();
    for member in under(&pids)? {
        if !member.zombie {
            live.insert(member);
        }
    }
    Ok(live.into_iter().collect())
}

fn send(members: &[Member], signal: c_int) -> io::Result<()> {
    for member in members {
        if alive(member)? {
            // SAFETY: kill takes two integers and touches no memory of ours.
            unsafe { libc::kill(member.pid, signal) };
        }
    }
    Ok(())
}

fn lineage(pid: i32) -> io::Result<Option<(i32, i32)>> {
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
fn arguments(pid: i32) -> io::Result<Vec<String>> {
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

/// The processes that hold a descriptor of the file `(device, inode)` open right now, among those
/// this user may inspect. A lock taken on a file lives as long as one of them keeps it open.
pub fn holders(device: u64, inode: u64) -> io::Result<Vec<Member>> {
    let mut found = Vec::new();
    for pid in all_pids()? {
        if descriptors(pid)?.into_iter().any(|fd| opens(pid, fd, device, inode))
            && let Some(member) = process(pid)?
        {
            found.push(member);
        }
    }
    Ok(found)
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

fn all_pids() -> io::Result<Vec<i32>> {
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

fn inspect(pid: i32) -> io::Result<Option<(Member, i32)>> {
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
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    #[test]
    fn the_table_holds_a_child_with_its_parent_its_own_group_and_its_arguments_as_a_list() {
        let mut child = Command::new("/bin/sleep").arg("600").process_group(0).stdin(Stdio::null()).spawn().unwrap();
        let pid = i32::try_from(child.id()).unwrap();
        let row = table().unwrap().into_iter().find(|entry| entry.pid == pid);
        kill_child(pid);
        child.wait().unwrap();
        let me = i32::try_from(std::process::id()).unwrap();
        assert_eq!(row, Some(Entry { pid, parent: me, group: pid, argv: vec!["/bin/sleep".into(), "600".into()] }));
    }

    struct Spawned(std::process::Child);
    impl Spawned {
        fn pid(&self) -> i32 {
            i32::try_from(self.0.id()).unwrap()
        }
    }
    impl Drop for Spawned {
        fn drop(&mut self) {
            kill_child(self.pid());
            self.0.wait().unwrap();
        }
    }

    #[test]
    fn command_output_and_cpu_belong_to_the_same_process_identity() {
        use std::io::BufRead;
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&directory).unwrap();
        let output = directory.join("job.output");
        let file = std::fs::File::create(&output).unwrap();
        let mut child = Spawned(Command::new("/bin/sh").args(["-c", "printf test; printf 'ready\\n' >&2; read line"])
            .stdin(Stdio::piped()).stdout(file).stderr(Stdio::piped()).spawn().unwrap());
        let mut ready = String::new();
        std::io::BufReader::new(child.0.stderr.take().unwrap()).read_line(&mut ready).unwrap();
        assert_eq!(ready, "ready\n");
        let member = process(child.pid()).unwrap().unwrap();
        let (path, bytes) = stdout_file(&member).unwrap().expect("stdout is the job's regular output file");
        assert_eq!(path.file_name(), output.file_name());
        assert_eq!(bytes, 4);
        assert!(cpu_time(&member).unwrap().is_some());
        let reused = Member { started: (member.started.0 + 1, member.started.1), ..member };
        assert_eq!(cpu_time(&reused).unwrap(), None);
        assert_eq!(stdout_file(&reused).unwrap(), None);
        drop(child);
        assert_eq!(cpu_time(&member).unwrap(), None);
    }

    /// A shell whose job, a `sleep` of a group of its own, has its PID read back.
    fn shell_with_job(script: &str) -> (Spawned, i32) {
        use std::io::BufRead;
        let mut shell = Command::new("/bin/sh").args(["-c", script]).process_group(0).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap();
        let stdout = shell.stdout.take().unwrap();
        let shell = Spawned(shell);
        let mut line = String::new();
        std::io::BufReader::new(stdout).read_line(&mut line).unwrap();
        (shell, line.trim().parse().unwrap())
    }

    #[test]
    fn a_tree_ends_whole_with_a_job_in_a_group_of_its_own_and_leaves_what_is_not_under_it() {
        let (shell, job) = shell_with_job("set -m; /bin/sleep 600 & echo $!; wait");
        let outsider = Spawned(Command::new("/bin/sleep").arg("600").stdin(Stdio::null()).spawn().unwrap());
        assert_ne!(group(job).unwrap(), group(shell.pid()).unwrap(), "the job has a group of its own");
        let tree = tree(shell.pid()).unwrap();
        assert_eq!(tree.iter().map(|member| member.pid).collect::<Vec<_>>(), [job]);
        end_tree(&tree, Duration::from_secs(30)).unwrap();
        assert!(!alive(&tree[0]).unwrap(), "the job ended");
        assert!(process(outsider.pid()).unwrap().is_some_and(|member| !member.zombie), "what is not under the shell goes on");
    }

    #[test]
    fn what_ignores_the_terminate_signal_is_killed_after_the_grace() {
        let (shell, job) = shell_with_job("trap '' TERM; set -m; /bin/sleep 600 & echo $!; wait");
        let tree = tree(shell.pid()).unwrap();
        assert_eq!(tree.iter().map(|member| member.pid).collect::<Vec<_>>(), [job]);
        end_tree(&tree, Duration::from_millis(50)).unwrap();
        assert!(!alive(&tree[0]).unwrap(), "the job ended");
    }

    #[test]
    fn a_member_whose_pid_names_another_process_by_now_is_left_alone() {
        let mut child = Command::new("/bin/sleep").arg("600").stdin(Stdio::null()).spawn().unwrap();
        let pid = i32::try_from(child.id()).unwrap();
        let mut stale = process(pid).unwrap().unwrap();
        stale.started.1 += 1;
        end_tree(&[stale], Duration::from_millis(50)).unwrap();
        let running = process(pid).unwrap().is_some_and(|member| !member.zombie);
        kill_child(pid);
        child.wait().unwrap();
        assert!(running, "that process was never signalled");
    }

    #[test]
    fn arguments_skip_the_executable_path_and_its_padding_and_stop_before_the_environment() {
        let mut buffer = 2i32.to_ne_bytes().to_vec();
        buffer.extend_from_slice(b"/bin/sh\0\0\0sh -c\0-c\0HOME=/x\0");
        assert_eq!(parse_arguments(&buffer), Some(vec!["sh -c".into(), "-c".into()]));
        assert_eq!(parse_arguments(&buffer[..10]), None, "cut short");
    }

    #[test]
    fn a_bounded_exit_wait_preserves_watches_after_a_timeout() {
        struct Blocked(std::process::Child);
        impl Blocked {
            fn new() -> Self {
                Self(Command::new("/bin/cat").env_clear().stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap())
            }
            fn end(&mut self) { self.0.kill().unwrap(); self.0.wait().unwrap(); }
        }
        impl Drop for Blocked {
            fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
        }
        let mut first = Blocked::new();
        let mut second = Blocked::new();
        let mut exits = Exits::new().unwrap();
        assert!(exits.wait_for(Duration::ZERO).unwrap());
        for child in [&first.0, &second.0] {
            exits.watch(&process(i32::try_from(child.id()).unwrap()).unwrap().unwrap()).unwrap();
        }
        assert!(!exits.wait_for(Duration::ZERO).unwrap());
        first.end();
        assert!(!exits.wait_for(Duration::ZERO).unwrap(), "the second process still owns its open stdin");
        second.end();
        assert!(exits.wait_for(Duration::ZERO).unwrap());
        exits.wait().unwrap();
    }

    #[test]
    fn a_group_lists_its_live_members_and_its_exits_reap_nothing() {
        let mut child = Command::new("/bin/sleep").arg("600").process_group(0).stdin(Stdio::null()).spawn().unwrap();
        let group = i32::try_from(child.id()).unwrap();
        let listed = members(group).unwrap();
        assert_eq!(listed.iter().map(|member| member.pid).collect::<Vec<_>>(), vec![group]);
        assert!(alive(&listed[0]).unwrap());
        let mut exits = Exits::new().unwrap();
        exits.watch(&listed[0]).unwrap();
        kill_child(group);
        exits.wait().unwrap();
        assert!(!alive(&listed[0]).unwrap(), "an exited, unreaped child is a zombie");
        assert!(members(group).unwrap().iter().all(|member| member.zombie), "only the unreaped zombie stays in the group");
        child.wait().unwrap();
        assert!(members(group).unwrap().is_empty());
    }

    #[test]
    fn a_group_footprint_sums_its_live_members_and_an_empty_group_holds_nothing() {
        let member = |pid, zombie| Member { pid, started: (0, 0), zombie };
        let held = |pid: i32| match pid {
            1 => Ok(Some(300)),
            2 => Ok(Some(40)),
            3 => Ok(None),
            _ => Ok(Some(1_000_000)),
        };
        assert_eq!(summed_footprint(vec![member(1, false), member(2, false)], held).unwrap(), 340, "every live member counts");
        assert_eq!(summed_footprint(vec![member(1, false), member(3, false)], held).unwrap(), 300, "a member gone by now holds nothing");
        assert_eq!(summed_footprint(vec![member(1, false), member(4, true)], held).unwrap(), 300, "a zombie holds nothing");
        assert_eq!(summed_footprint(vec![], held).unwrap(), 0);
    }

    #[test]
    fn the_footprint_of_running_processes_is_read_from_the_kernel_and_ends_with_them() {
        let mut leader = Command::new("/bin/sleep").arg("600").process_group(0).stdin(Stdio::null()).spawn().unwrap();
        let group = i32::try_from(leader.id()).unwrap();
        let mut member = Command::new("/bin/sleep").arg("600").process_group(group).stdin(Stdio::null()).spawn().unwrap();
        assert!(process_footprint(group).unwrap().expect("the leader runs") > 0, "a running process holds memory");
        assert!(footprint(group).unwrap() > 0, "a group of running processes holds memory");
        for child in [&mut member, &mut leader] {
            kill_child(i32::try_from(child.id()).unwrap());
            child.wait().unwrap();
        }
        assert_eq!(footprint(group).unwrap(), 0);
    }

    #[test]
    fn the_peer_of_a_socket_is_the_process_at_its_other_end() {
        let (here, _there) = std::os::unix::net::UnixStream::pair().unwrap();
        let me = peer(&here).unwrap().expect("this process is alive");
        assert_eq!(me.pid, i32::try_from(std::process::id()).unwrap());
        assert!(alive(&me).unwrap());
    }

    #[test]
    fn a_process_is_named_by_its_start_and_its_parent_is_found() {
        let mut child = Command::new("/bin/sleep").arg("600").stdin(Stdio::null()).spawn().unwrap();
        let pid = i32::try_from(child.id()).unwrap();
        let named = process(pid).unwrap().expect("the child runs");
        assert!(alive(&named).unwrap());
        assert_eq!(parent(pid).unwrap().map(|parent| parent.pid), Some(i32::try_from(std::process::id()).unwrap()));
        kill_child(pid);
        child.wait().unwrap();
        assert!(!alive(&named).unwrap(), "a reaped process is gone");
        assert!(process(pid).unwrap().is_none_or(|now| now.started != named.started), "a reused PID is another process");
    }

    #[test]
    fn the_holders_of_a_file_are_the_processes_that_keep_it_open() {
        use std::os::unix::fs::MetadataExt;
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let (device, inode) = (file.metadata().unwrap().dev(), file.metadata().unwrap().ino());
        let mut child = Command::new("/bin/sleep").arg("600").stdin(Stdio::from(file)).spawn().unwrap();
        let pid = i32::try_from(child.id()).unwrap();
        let held = holders(device, inode).unwrap();
        assert!(held.iter().any(|member| member.pid == pid), "the child holds the file it reads: {held:?}");
        assert!(held.iter().all(|member| member.pid != i32::try_from(std::process::id()).unwrap()), "this process gave its descriptor away");
        assert_eq!(group(pid).unwrap(), group(i32::try_from(std::process::id()).unwrap()).unwrap(), "the child stays in this group");
        kill_child(pid);
        child.wait().unwrap();
        assert!(holders(device, inode).unwrap().iter().all(|member| member.pid != pid), "a process that ended holds nothing");
    }

    fn kill_child(pid: i32) {
        // SAFETY: kill on our own child's PID, before it is reaped.
        assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    }
}
