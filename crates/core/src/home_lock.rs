// implements: state-machines
//! Admission barrier for service identity recovery. Locks live for the process /
//! setup operation; never remove the lock file (that would split the lock domain).
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};
use alondra_process_group::{Member, alive, process};
pub const RECOVERY: &str = "service-recovery.json";
const LOCK_FILE: &str = "service-home.lock";
const DAEMON_LOCK_FILE: &str = "daemon.lock";
pub struct HomeLock {
    file: File,
}
/// A forked child holds a duplicate of this descriptor until it execs, and closing only
/// our copy would keep the lock alive in it. Unlocking releases every duplicate.
impl Drop for HomeLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}
impl HomeLock {
    pub fn shared(home: &Path) -> io::Result<Self> {
        Self::acquire(home, false)
    }
    pub fn recovery(home: &Path) -> io::Result<Self> {
        Self::acquire(home, true)
    }
    /// The one daemon that writes `home`'s domain database: a second daemon on the same HOME is
    /// refused before it opens it, so restart recovery never runs over a live daemon's work.
    ///
    /// A daemon killed while it started a program leaves the lock with that child until the child
    /// execs or exits. The holder the file names is dead then, so this calls `waiting` and blocks
    /// until the kernel says the lock changed.
    pub fn daemon(home: &Path, mut waiting: impl FnMut()) -> io::Result<Self> {
        let file = Self::open(home, DAEMON_LOCK_FILE)?;
        let changes = LockChanges::of(&file)?;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) => {}
                Err(fs::TryLockError::Error(error)) => return Err(error),
            }
            if holder_may_live(&file)? {
                return Err(io::Error::other(format!("another Alondra daemon is running on {}; stop it first", home.display())));
            }
            waiting();
            changes.wait()?;
        }
        let lock = Self { file };
        record_holder(&lock.file)?;
        Ok(lock)
    }
    fn acquire(home: &Path, exclusive: bool) -> io::Result<Self> {
        let file = Self::open(home, LOCK_FILE)?;
        let result = if exclusive {
            file.try_lock()
        } else {
            file.try_lock_shared()
        };
        result.map_err(|_| {
            io::Error::other("Alondra HOME is busy; stop its daemon before service recovery")
        })?;
        Ok(Self { file })
    }
    fn open(home: &Path, name: &str) -> io::Result<File> {
        keep_private(home)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(home.join(name))?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("HOME lock must be a regular file"));
        }
        Ok(file)
    }
}
fn record_holder(file: &File) -> io::Result<()> {
    let own = process(std::process::id() as i32)?.ok_or_else(|| io::Error::other("cannot identify this daemon's process"))?;
    file.set_len(0)?;
    file.write_all_at(format!("{} {} {}\n", own.pid, own.started.0, own.started.1).as_bytes(), 0)
}
/// Whether the holder named in the lock file still runs. A file that names none was locked by an
/// older version, or by a daemon about to write its name: both count as alive.
fn holder_may_live(file: &File) -> io::Result<bool> {
    let mut bytes = [0u8; 128];
    let read = file.read_at(&mut bytes, 0)?;
    recorded_holder(&bytes[..read]).map_or(Ok(true), |holder| alive(&holder))
}
fn recorded_holder(bytes: &[u8]) -> Option<Member> {
    let mut fields = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?.split(' ');
    let holder = Member {
        pid: fields.next()?.parse().ok()?,
        started: (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?),
        zombie: false,
    };
    fields.next().is_none().then_some(holder)
}
/// The kernel's word that a lock file was unlocked, by whichever process held it last, or that a
/// new holder wrote its name. A change after `of` is kept until `wait` reads it.
struct LockChanges {
    queue: OwnedFd,
}
impl LockChanges {
    fn of(file: &File) -> io::Result<Self> {
        // SAFETY: kqueue takes no arguments; a non-negative result is a new descriptor we own.
        let queue = unsafe { libc::kqueue() };
        if queue < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `queue` is a fresh descriptor owned by nothing else.
        let queue = unsafe { OwnedFd::from_raw_fd(queue) };
        let change = libc::kevent {
            ident: file.as_raw_fd() as usize,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags: libc::NOTE_FUNLOCK | libc::NOTE_WRITE,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        // SAFETY: one change from a valid kevent, no event list.
        if unsafe { libc::kevent(queue.as_raw_fd(), &change, 1, std::ptr::null_mut(), 0, std::ptr::null()) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { queue })
    }
    fn wait(&self) -> io::Result<()> {
        loop {
            let mut fired = std::mem::MaybeUninit::<libc::kevent>::uninit();
            // SAFETY: room for the one event asked for, which is not read.
            if unsafe { libc::kevent(self.queue.as_raw_fd(), std::ptr::null(), 0, fired.as_mut_ptr(), 1, std::ptr::null()) } >= 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
}
/// The home holds the user's uploads, kept results and log, which are written with the process
/// umask: only its owner may enter it, whoever created it.
fn keep_private(home: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(home)?;
    let mode = fs::metadata(home)?.permissions().mode();
    if mode & 0o077 != 0 {
        fs::set_permissions(home, fs::Permissions::from_mode(mode & 0o700))?;
    }
    Ok(())
}
pub fn lock_path(home: &Path) -> std::path::PathBuf {
    home.join(LOCK_FILE)
}
/// Whether a process holds a lock on `home`: a running daemon holds it shared for its whole life.
/// A caller that holds its own lock on `home` sees itself.
pub fn in_use(home: &Path) -> io::Result<bool> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(home.join(LOCK_FILE))
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    match file.try_lock() {
        Ok(()) => file.unlock().map(|()| false),
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}
/// Call only after holding a home lock and before loading any local trust.
pub fn ensure_ready(home: &Path) -> io::Result<()> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(home.join(RECOVERY))
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("recovery state must be a regular file"));
    }
    let value: serde_json::Value = serde_json::from_reader(file).map_err(io::Error::other)?;
    if value["version"] != 1 || value["phase"] != "committed" {
        return Err(io::Error::other(
            "service recovery is pending; resume alondra mac reset-identity before starting the daemon",
        ));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclusive_recovery_blocks_daemon_and_shared_readers_block_recovery() {
        let scratch_directory = crate::test_support::Directory::new();
        let home = scratch_directory.parent().unwrap().join(format!("alondra-home-lock-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        let a = HomeLock::shared(&home).unwrap();
        let b = HomeLock::shared(&home).unwrap();
        assert!(HomeLock::recovery(&home).is_err());
        drop(a);
        drop(b);
        let recovery = HomeLock::recovery(&home).unwrap();
        assert!(HomeLock::shared(&home).is_err());
        fs::write(home.join(RECOVERY), br#"{"version":1,"phase":"prepared"}"#).unwrap();
        assert!(ensure_ready(&home).is_err());
        fs::write(home.join(RECOVERY), br#"{"version":1,"phase":"committed"}"#).unwrap();
        ensure_ready(&home).unwrap();
        drop(recovery);
        fs::remove_dir_all(home).unwrap();
    }
    #[test]
    fn only_the_owner_may_enter_the_home() {
        let scratch = crate::test_support::Directory::new();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let fresh = scratch.join("fresh").join("alondra");
        drop(HomeLock::shared(&fresh).unwrap());
        assert_eq!(mode(&fresh), 0o700, "a home the lock creates");
        let open = scratch.join("open");
        fs::create_dir(&open).unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
        drop(HomeLock::daemon(&open, || {}).unwrap());
        assert_eq!(mode(&open), 0o700, "a home someone else created readable");
    }
    #[test]
    fn in_use_is_read_from_the_lock_whatever_its_error_says() {
        let home = crate::test_support::Directory::new();
        assert!(!in_use(&home).unwrap(), "no lock file yet");
        let daemon = HomeLock::shared(&home).unwrap();
        assert!(in_use(&home).unwrap());
        drop(daemon);
        assert!(!in_use(&home).unwrap());
        let recovery = HomeLock::recovery(&home).unwrap();
        assert!(in_use(&home).unwrap());
        drop(recovery);
        assert!(!in_use(&home).unwrap());
        HomeLock::shared(&home).unwrap();
    }
    const CRASHING_DAEMON_HOME: &str = "ALONDRA_TEST_CRASHING_DAEMON_HOME";

    /// Holds the daemon's lock, forks a child that keeps its duplicate until stdin closes, as one
    /// caught before its exec does, and stays until it is killed.
    fn crashing_daemon(home: &Path) -> ! {
        let _lock = HomeLock::daemon(home, || {}).unwrap();
        // SAFETY: the child calls only read and _exit.
        let child = unsafe { libc::fork() };
        assert!(child >= 0, "fork");
        if child == 0 {
            let mut byte = 0u8;
            unsafe {
                libc::read(0, (&raw mut byte).cast(), 1);
                libc::_exit(0);
            }
        }
        eprintln!("daemon holds its lock");
        loop {
            unsafe { libc::pause() };
        }
    }

    #[test]
    fn a_start_after_a_crash_waits_for_the_dead_daemons_child_to_let_go_of_the_lock() {
        use std::io::BufRead;
        if let Some(home) = std::env::var_os(CRASHING_DAEMON_HOME) {
            crashing_daemon(Path::new(&home));
        }
        let home = crate::test_support::Directory::new();
        let mut daemon = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "home_lock::tests::a_start_after_a_crash_waits_for_the_dead_daemons_child_to_let_go_of_the_lock", "--nocapture"])
            .env(CRASHING_DAEMON_HOME, &*home)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut child_holds = daemon.stdin.take();
        let started = io::BufReader::new(daemon.stderr.take().unwrap()).lines().map_while(Result::ok).any(|line| line.contains("daemon holds its lock"));
        let while_alive = HomeLock::daemon(&home, || panic!("a live daemon is refused, never waited for")).err();
        daemon.kill().unwrap();
        daemon.wait().unwrap();
        assert!(started, "the daemon took its lock");
        assert!(while_alive.is_some_and(|error| error.to_string().contains("another Alondra daemon")));

        let mut waits = 0;
        let next = HomeLock::daemon(&home, || {
            waits += 1;
            drop(child_holds.take());
        });
        next.unwrap();
        assert_eq!(waits, 1, "the dead daemon's child still held the lock");
    }

    #[test]
    fn a_daemon_that_takes_the_lock_during_the_wait_is_refused_as_alive() {
        let home = crate::test_support::Directory::new();
        let newcomer = HomeLock::open(&home, DAEMON_LOCK_FILE).unwrap();
        newcomer.write_all_at(format!("{} 1 1\n", std::process::id()).as_bytes(), 0).unwrap();
        newcomer.try_lock().unwrap();
        let mut waits = 0;
        let refused = HomeLock::daemon(&home, || {
            waits += 1;
            record_holder(&newcomer).unwrap();
        });
        assert!(refused.is_err_and(|error| error.to_string().contains("another Alondra daemon")));
        assert!(waits >= 1, "the name in the file was of a process that is gone");
    }

    #[test]
    fn a_lock_that_names_no_holder_is_a_live_daemons() {
        let home = crate::test_support::Directory::new();
        let older = HomeLock::open(&home, DAEMON_LOCK_FILE).unwrap();
        older.try_lock().unwrap();
        assert!(HomeLock::daemon(&home, || panic!("an older daemon writes no name")).is_err());
    }

    /// Holds a child between fork and exec, where it owns duplicates of every descriptor
    /// in this process, including other threads' close-on-exec lock descriptors.
    fn paused_fork() -> (std::thread::JoinHandle<()>, libc::c_int) {
        use std::os::unix::process::CommandExt;
        let (mut forked, mut release) = ([0; 2], [0; 2]);
        assert_eq!(unsafe { libc::pipe(forked.as_mut_ptr()) }, 0);
        assert_eq!(unsafe { libc::pipe(release.as_mut_ptr()) }, 0);
        let (forked_write, release_read) = (forked[1], release[0]);
        let child = std::thread::spawn(move || {
            let mut command = std::process::Command::new("/usr/bin/true");
            unsafe {
                command.pre_exec(move || {
                    let mut byte = 0u8;
                    libc::write(forked_write, (&raw const byte).cast(), 1);
                    libc::read(release_read, (&raw mut byte).cast(), 1);
                    Ok(())
                });
            }
            assert!(command.status().unwrap().success());
        });
        let mut byte = 0u8;
        assert_eq!(unsafe { libc::read(forked[0], (&raw mut byte).cast(), 1) }, 1);
        for fd in [forked[0], forked[1], release[0]] {
            unsafe { libc::close(fd) };
        }
        (child, release[1])
    }

    #[test]
    fn dropped_lock_is_free_while_another_thread_is_forking() {
        let scratch_directory = crate::test_support::Directory::new();
        let home = scratch_directory.parent().unwrap().join(format!("alondra-home-lock-fork-{}", std::process::id()));
        let recovery = HomeLock::recovery(&home).unwrap();
        let (child, release) = paused_fork();
        drop(recovery);
        let reacquired = HomeLock::recovery(&home);
        unsafe {
            libc::write(release, [0u8].as_ptr().cast(), 1);
            libc::close(release);
        }
        child.join().unwrap();
        reacquired.unwrap();
        fs::remove_dir_all(home).unwrap();
    }
}

/// Public identity follows the same config pointer as the signing key. Legacy
/// no-config callers retain their original path; service startup requires config.
pub fn public_identity_path(home: &Path) -> io::Result<std::path::PathBuf> {
    #[derive(serde::Deserialize)]
    struct Config {
        signing_key_path: std::path::PathBuf,
    }
    let path = home.join("service.toml");
    let config = match fs::read_to_string(path) {
        Ok(value) => toml::from_str::<Config>(&value).map_err(io::Error::other)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(home.join("service-keys/public.json"));
        }
        Err(error) => return Err(error),
    };
    if config.signing_key_path.is_absolute()
        || !config
            .signing_key_path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(io::Error::other(
            "service signing key must be relative to HOME",
        ));
    }
    let parent = home
        .join(config.signing_key_path)
        .parent()
        .ok_or_else(|| io::Error::other("missing key parent"))?
        .to_owned();
    if !parent.canonicalize()?.starts_with(home.canonicalize()?) {
        return Err(io::Error::other("service signing key escapes HOME"));
    }
    Ok(parent.join("public.json"))
}
