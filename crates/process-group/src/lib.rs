//! What a supervisor that owns a process group needs from the kernel and cannot ask for in safe Rust:
//! who is still in the group, which process is at the other end of a Unix socket, and a wait for
//! processes to exit that reaps nothing. The supervisor decides; this only asks.
#![deny(unsafe_op_in_unsafe_fn)]
pub mod owner;
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod platform;
#[cfg(test)]
#[path = "../../test_support.rs"]
mod test_support;

pub use platform::{Exits, cpu_time, executable, members, peer, process_footprint, stdout_file};
#[cfg(target_os = "macos")]
pub use platform::{starting, wait_started};
use platform::{all_pids, arguments, inspect, lineage, opens_file, parent_pid};
use std::collections::BTreeSet;
use std::ffi::c_int;
use std::io;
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

/// The parent of the process `pid` names right now.
pub fn parent(pid: i32) -> io::Result<Option<Member>> {
    match parent_pid(pid)? {
        Some(parent) => process(parent),
        None => Ok(None),
    }
}

/// Whether `member` is still that same process and has not exited.
pub fn alive(member: &Member) -> io::Result<bool> {
    Ok(inspect(member.pid)?.is_some_and(|(now, _)| now.started == member.started && !now.zombie))
}

/// The bytes the live processes of `group` hold, as the kernel charges them: unlike the resident size
/// it keeps counting pages compressed or swapped out. Processes that moved to a group of their own are not counted.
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

/// Every process this user may inspect right now.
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

/// The processes that hold a descriptor of the file `(device, inode)` open right now, among those
/// this user may inspect. A lock taken on a file lives as long as one of them keeps it open.
pub fn holders(device: u64, inode: u64) -> io::Result<Vec<Member>> {
    let mut found = Vec::new();
    for pid in all_pids()? {
        if opens_file(pid, device, inode)?
            && let Some(member) = process(pid)?
        {
            found.push(member);
        }
    }
    Ok(found)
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
