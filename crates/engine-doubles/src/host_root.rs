//! The folder of a test's SDK hosts: the test owns every host started under it, and a reaper
//! empties it when the test ends, however it ends.
use crate::test_support::Directory;
use std::path::Path;

/// Reads until the test process that started it closes the pipe. It leaves alone only after `done`:
/// a dying process closes its files before it stops being this one's parent, so nothing else tells
/// a test that ended from one that was cut. Then it kills every process still holding a file under
/// the folder, a host with its whole group, waits for each to exit, and removes the folder.
const REAPER: &str = r#"
import os, select, shutil, signal, subprocess, sys
root, owner = sys.argv[1], int(sys.argv[2])
if sys.stdin.buffer.read() == b'done':
    sys.exit(0)
def holders():
    if sys.platform == 'darwin':
        return subprocess.run(['/usr/sbin/lsof', '-t', '+D', root], capture_output=True, text=True).stdout.split()
    folder, found = os.path.realpath(root), []
    for pid in filter(str.isdigit, os.listdir('/proc')):
        try:
            descriptors = f'/proc/{pid}/fd'
            held = [os.readlink(f'/proc/{pid}/cwd')] + [os.readlink(f'{descriptors}/{fd}') for fd in os.listdir(descriptors)]
        except OSError:
            continue
        if any(path == folder or path.startswith(folder + os.sep) for path in held):
            found.append(pid)
    return found
listed = holders()
exits = select.kqueue() if sys.platform == 'darwin' else select.poll()
watched = 0
def watch(pid):
    if sys.platform == 'darwin':
        exits.control([select.kevent(pid, select.KQ_FILTER_PROC, select.KQ_EV_ADD | select.KQ_EV_ONESHOT, select.KQ_NOTE_EXIT)], 0)
    else:
        exits.register(os.pidfd_open(pid), select.POLLIN)
def ended():
    if sys.platform == 'darwin':
        return len(exits.control(None, watched))
    ready = exits.poll()
    for descriptor, _ in ready:
        exits.unregister(descriptor)
        os.close(descriptor)
    return len(ready)
for pid in {int(pid) for pid in listed} - {owner}:
    try:
        leads = os.getpgid(pid) == pid
    except ProcessLookupError:
        continue
    members = subprocess.run(['/usr/bin/pgrep', '-g', str(pid)], capture_output=True, text=True).stdout.split() if leads else [pid]
    for member in members:
        try:
            watch(int(member))
            watched += 1
        except ProcessLookupError:
            pass
    try:
        (os.killpg if leads else os.kill)(pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
while watched:
    watched -= ended()
shutil.rmtree(os.path.dirname(root), ignore_errors=True)
"#;

/// The folder of a test's SDK hosts: the test owns every host started under it. Dropping it kills
/// each host left with its whole process group, and fails the test that left one running; if the
/// test process dies without unwinding (a timeout, a kill), its reaper kills them instead.
pub struct HostRoot {
    reaper: std::process::Child,
    directory: Directory,
}

impl HostRoot {
    pub fn new() -> Self {
        use std::os::unix::process::CommandExt;
        let directory = Directory::for_unix_socket();
        let reaper = std::process::Command::new("/usr/bin/python3")
            .args(["-I", "-c", REAPER])
            .arg(&*directory)
            .arg(std::process::id().to_string())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .process_group(0)
            .spawn()
            .expect("start the hosts' reaper");
        Self { reaper, directory }
    }

    /// Kills the process group of every host still running here and waits for each to end: the
    /// hosts it killed.
    pub fn kill_hosts(&self) -> Vec<String> {
        use std::os::unix::fs::MetadataExt;
        let Ok(folders) = std::fs::read_dir(self.directory.join("h")) else {
            return Vec::new();
        };
        let me = std::process::id() as i32;
        let mut killed = Vec::new();
        for folder in folders {
            let folder = folder.unwrap().path();
            let Ok(lock) = std::fs::metadata(folder.join("host.lock")) else {
                continue;
            };
            for holder in alondra_process_group::holders(lock.dev(), lock.ino()).unwrap() {
                if holder.pid == me || holder.zombie || alondra_process_group::group(holder.pid).unwrap() != Some(holder.pid) {
                    continue;
                }
                let held = holding(holder.pid, &folder.join("host.lock"));
                let mut exits = alondra_process_group::Exits::new().unwrap();
                for member in alondra_process_group::members(holder.pid).unwrap().iter().filter(|member| !member.zombie) {
                    exits.watch(member).unwrap();
                }
                assert_eq!(unsafe { libc::killpg(holder.pid, libc::SIGKILL) }, 0, "kill the group of {holder}");
                exits.wait().unwrap();
                killed.push(format!("{} ({holder}; {held})", folder.file_name().unwrap().to_string_lossy()));
            }
        }
        killed
    }
}

/// Who `pid` is and how it holds `lock`, so a host left running says which process it was: its
/// command, the process that started it, and the descriptors that keep the lock open.
fn holding(pid: i32, lock: &Path) -> String {
    let table = alondra_process_group::table().unwrap_or_default();
    let command = |pid: i32| table.iter().find(|entry| entry.pid == pid).map_or_else(|| "?".to_owned(), |entry| entry.argv.join(" ").chars().take(200).collect());
    let parent = table.iter().find(|entry| entry.pid == pid).map(|entry| entry.parent);
    let descriptors = descriptors(pid, lock);
    format!("command: {}; parent: {}; holds host.lock as descriptor {}",
        command(pid), parent.map_or_else(|| "?".to_owned(), |parent| format!("{parent} {}", command(parent))), if descriptors.is_empty() { "?" } else { &descriptors })
}

#[cfg(target_os = "macos")]
fn descriptors(pid: i32, lock: &Path) -> String {
    std::process::Command::new("/usr/sbin/lsof").args(["-nP", "-a", "-F", "fn", "-p", &pid.to_string()]).arg("--").arg(lock).output()
        .map(|output| String::from_utf8_lossy(&output.stdout).lines().filter_map(|line| line.strip_prefix('f')).collect::<Vec<_>>().join(","))
        .unwrap_or_default()
}

#[cfg(target_os = "linux")]
fn descriptors(pid: i32, lock: &Path) -> String {
    let lock = std::fs::canonicalize(lock).unwrap_or_else(|_| lock.to_path_buf());
    std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten()
        .filter(|descriptor| std::fs::read_link(descriptor.path()).is_ok_and(|held| held == lock))
        .map(|descriptor| descriptor.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>().join(",")
}

impl std::ops::Deref for HostRoot {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.directory
    }
}

impl AsRef<Path> for HostRoot {
    fn as_ref(&self) -> &Path {
        &self.directory
    }
}

impl HostRoot {
    fn end_reaper(&mut self) {
        use std::io::Write;
        if let Some(mut pipe) = self.reaper.stdin.take() {
            let _ = pipe.write_all(b"done");
        }
        self.reaper.wait().unwrap();
    }

    /// What a dying test process does first: its pipe closes while it is still the reaper's parent.
    pub fn close_reaper_pipe(&mut self) {
        drop(self.reaper.stdin.take());
        self.reaper.wait().unwrap();
    }
}

impl Drop for HostRoot {
    fn drop(&mut self) {
        let left = self.kill_hosts();
        self.end_reaper();
        if !left.is_empty() && !std::thread::panicking() {
            panic!("the test left SDK hosts running: {}", left.join(", "));
        }
    }
}
