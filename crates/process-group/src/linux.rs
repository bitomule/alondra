use crate::{Member, alive};
use std::collections::BTreeMap;
use std::ffi::c_int;
use std::io;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The fields of `/proc/<pid>/stat` after the command name, which may hold spaces and parentheses.
struct Stat {
    state: u8,
    parent: i32,
    group: i32,
    flags: u64,
    cpu_ticks: u64,
    start_ticks: u64,
}

fn gone(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound || error.raw_os_error() == Some(libc::ESRCH)
}

fn read(pid: i32, file: &str) -> io::Result<Option<Vec<u8>>> {
    match std::fs::read(format!("/proc/{pid}/{file}")) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if gone(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

fn parse_stat(text: &[u8]) -> Option<Stat> {
    let rest = &text[text.iter().rposition(|byte| *byte == b')')? + 1..];
    let fields: Vec<&str> = std::str::from_utf8(rest).ok()?.split_ascii_whitespace().collect();
    let number = |index: usize| fields.get(index)?.parse::<u64>().ok();
    Some(Stat {
        state: *fields.first()?.as_bytes().first()?,
        parent: fields.get(1)?.parse().ok()?,
        group: fields.get(2)?.parse().ok()?,
        flags: number(6)?,
        cpu_ticks: number(11)?.saturating_add(number(12)?),
        start_ticks: number(19)?,
    })
}

fn stat(pid: i32) -> io::Result<Option<Stat>> {
    if pid <= 0 {
        return Ok(None);
    }
    let Some(text) = read(pid, "stat")? else { return Ok(None) };
    parse_stat(&text).map(Some).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

fn ticks_per_second() -> u64 {
    // SAFETY: sysconf reads a constant of the system.
    u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok().filter(|ticks| *ticks > 0).unwrap_or(100)
}

fn member(pid: i32, stat: &Stat) -> Member {
    let hertz = ticks_per_second();
    let started = (stat.start_ticks / hertz, stat.start_ticks % hertz * 1_000_000 / hertz);
    Member { pid, started, zombie: matches!(stat.state, b'Z' | b'X') }
}

/// The kernel counts a start from the boot, so the birth recorded on disk carries which boot it was.
pub(crate) fn birth(member: &Member) -> u64 {
    let boot = std::fs::read("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    let boot = boot.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));
    boot.wrapping_add(member.started.0.saturating_mul(1_000_000).saturating_add(member.started.1))
}

pub(crate) fn inspect(pid: i32) -> io::Result<Option<(Member, i32)>> {
    Ok(stat(pid)?.map(|stat| (member(pid, &stat), stat.group)))
}

pub(crate) fn lineage(pid: i32) -> io::Result<Option<(i32, i32)>> {
    Ok(stat(pid)?.map(|stat| (stat.parent, stat.group)))
}

pub(crate) fn parent_pid(pid: i32) -> io::Result<Option<i32>> {
    Ok(stat(pid)?.map(|stat| stat.parent))
}

pub(crate) fn all_pids() -> io::Result<Vec<i32>> {
    let mut pids = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        if let Some(pid) = entry?.file_name().to_str().and_then(|name| name.parse().ok()) {
            pids.push(pid);
        }
    }
    Ok(pids)
}

/// `PF_FORKNOEXEC` of the kernel's `<linux/sched.h>`, which `libc` does not define.
const PF_FORKNOEXEC: u64 = 0x40;

/// Whether `pid` is a child this process is still starting: forked, with a copy of every descriptor
/// this process had open, and not yet the program it was started for. Its `exec` closes the copies.
pub fn starting(pid: i32) -> io::Result<bool> {
    let me = i32::try_from(std::process::id()).map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(stat(pid)?.is_some_and(|stat| stat.parent == me && stat.flags & PF_FORKNOEXEC != 0))
}

/// The processes whose group is `group` right now, zombies included.
pub fn members(group: i32) -> io::Result<Vec<Member>> {
    let mut found = Vec::new();
    for pid in all_pids()? {
        if let Some((member, _)) = inspect(pid)?.filter(|(_, pgid)| *pgid == group) {
            found.push(member);
        }
    }
    Ok(found)
}

/// The full path of the program `pid` runs; none once it is gone or when it is another user's.
pub fn executable(pid: i32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// The process at the other end of the connected Unix socket `stream`, as the kernel records it.
pub fn peer(stream: &impl AsFd) -> io::Result<Option<Member>> {
    let mut credentials = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut size = libc::socklen_t::try_from(size_of::<libc::ucred>()).expect("ucred fits in socklen_t");
    // SAFETY: getsockopt writes at most `size` bytes into the ucred it is given.
    let result = unsafe {
        libc::getsockopt(
            stream.as_fd().as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut credentials).cast(),
            &mut size,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(inspect(credentials.pid)?.map(|(member, _)| member))
}

/// The bytes the process `pid` holds, resident or swapped out, as [`crate::footprint`] counts them;
/// none once it is gone.
pub fn process_footprint(pid: i32) -> io::Result<Option<u64>> {
    let Some(status) = read(pid, "status")? else { return Ok(None) };
    let status = String::from_utf8_lossy(&status);
    let kilobytes: u64 = status
        .lines()
        .filter_map(|line| line.strip_prefix("VmRSS:").or_else(|| line.strip_prefix("VmSwap:")))
        .filter_map(|value| value.split_ascii_whitespace().next()?.parse::<u64>().ok())
        .sum();
    Ok(Some(kilobytes.saturating_mul(1024)))
}

/// Cumulative CPU nanoseconds charged to this exact process, or unknown if it exited or
/// its PID was reused. Failed measurements never stand for zero CPU.
pub fn cpu_time(process: &Member) -> io::Result<Option<u64>> {
    let Some(stat) = stat(process.pid)? else { return Ok(None) };
    let now = member(process.pid, &stat);
    if now.started != process.started || now.zombie {
        return Ok(None);
    }
    Ok(Some(stat.cpu_ticks.saturating_mul(1_000_000_000 / ticks_per_second())))
}

/// The arguments of `pid`, from `/proc/<pid>/cmdline`: each ends in a NUL.
pub(crate) fn arguments(pid: i32) -> io::Result<Vec<String>> {
    let mut bytes = read(pid, "cmdline")?.unwrap_or_default();
    if bytes.pop().is_none() {
        return Ok(Vec::new());
    }
    Ok(bytes.split(|byte| *byte == 0).map(|argument| String::from_utf8_lossy(argument).into_owned()).collect())
}

/// The regular file a command writes to stdout, as the kernel sees it. This does not open or
/// walk the path.
pub fn stdout_file(member: &Member) -> io::Result<Option<(PathBuf, u64)>> {
    if !alive(member)? {
        return Ok(None);
    }
    let descriptor = format!("/proc/{}/fd/1", member.pid);
    let (Ok(path), Ok(metadata)) = (std::fs::read_link(&descriptor), std::fs::metadata(&descriptor)) else { return Ok(None) };
    if !metadata.is_file() {
        return Ok(None);
    }
    Ok(alive(member)?.then_some((path, metadata.len())))
}

/// Whether `pid` holds the file open; a process that is gone or not this user's holds nothing.
pub(crate) fn opens_file(pid: i32, device: u64, inode: u64) -> io::Result<bool> {
    let entries = match std::fs::read_dir(format!("/proc/{pid}/fd")) {
        Ok(entries) => entries,
        Err(error) if gone(&error) || error.kind() == io::ErrorKind::PermissionDenied => return Ok(false),
        Err(error) => return Err(error),
    };
    Ok(entries
        .filter_map(Result::ok)
        .filter_map(|entry| std::fs::metadata(entry.path()).ok())
        .any(|file| file.dev() == device && file.ino() == inode))
}

/// The kernel's word that processes exited, without reaping any of them: one `pidfd` each.
pub struct Exits {
    pending: BTreeMap<i32, OwnedFd>,
}

impl Exits {
    pub fn new() -> io::Result<Self> {
        Ok(Self { pending: BTreeMap::new() })
    }

    /// Waits for `member`'s exit unless it is already gone or is no longer that process.
    pub fn watch(&mut self, member: &Member) -> io::Result<()> {
        // SAFETY: pidfd_open takes a PID and flags; a non-negative result is a descriptor we own.
        let descriptor = unsafe { libc::syscall(libc::SYS_pidfd_open, member.pid, 0) };
        if descriptor < 0 {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(libc::ESRCH) { Ok(()) } else { Err(error) };
        }
        let descriptor = c_int::try_from(descriptor).map_err(|_| io::ErrorKind::InvalidData)?;
        // SAFETY: `descriptor` is a fresh descriptor owned by nothing else.
        let descriptor = unsafe { OwnedFd::from_raw_fd(descriptor) };
        if alive(member)? {
            self.pending.insert(member.pid, descriptor);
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
            let mut waiting: Vec<libc::pollfd> = self.pending.values().map(|descriptor| libc::pollfd { fd: descriptor.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
            let timeout = deadline.map_or(-1, |deadline| c_int::try_from(deadline.saturating_duration_since(Instant::now()).as_nanos().div_ceil(1_000_000)).unwrap_or(c_int::MAX));
            // SAFETY: `waiting` holds exactly the number of entries given and outlives the call.
            let ready = unsafe { libc::poll(waiting.as_mut_ptr(), waiting.len() as libc::nfds_t, timeout) };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            let exited: Vec<c_int> = waiting.iter().filter(|entry| entry.revents != 0).map(|entry| entry.fd).collect();
            self.pending.retain(|_, descriptor| !exited.contains(&descriptor.as_raw_fd()));
            if ready == 0 && deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stat_line_is_read_past_a_command_name_with_spaces_and_parentheses() {
        let line = b"42 (a) b (c) Z 7 9 9 0 -1 4 0 0 0 0 3 5 0 0 20 0 1 0 1234 0 0";
        let stat = parse_stat(line).expect("the line is whole");
        assert_eq!((stat.state, stat.parent, stat.group, stat.cpu_ticks, stat.start_ticks), (b'Z', 7, 9, 8, 1234));
        assert!(parse_stat(&line[..20]).is_none(), "cut short");
    }
}
