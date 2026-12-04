//! The process a scenario's Claude host runs as: `host_relay <socket> <back> <interrupted>`. It listens on the
//! host's socket, as the real host does, and holds the lock of the host's folder on its input for as
//! long as it lives. Each connection the daemon opens is relayed, byte for byte, to the scenario's
//! host on `back`, which speaks the protocol. The daemon thus finds in this process what it finds
//! in a real host: the peer of its socket, the holder of the lock and the leader of the group it ends.
//! Like a real host it never writes to its output once it listens: the daemon that read it may be
//! gone. A SIGINT does not end it: as the real host does, it first tells the scenario's host, on
//! `interrupted`, to interrupt the turn it runs and close, and goes when that host ends it.

use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

/// How long this relay takes to exit once told to stop, when the scenario's world says so.
static SLOW_EXIT_MS: AtomicU64 = AtomicU64::new(0);

extern "C" fn exit_slowly(_: libc::c_int) {
    let millis = SLOW_EXIT_MS.load(Ordering::SeqCst);
    let pause = libc::timespec { tv_sec: (millis / 1000) as libc::time_t, tv_nsec: ((millis % 1000) * 1_000_000) as libc::c_long };
    // SAFETY: nanosleep and _exit are async-signal-safe.
    unsafe {
        libc::nanosleep(&pause, std::ptr::null_mut());
        libc::_exit(0)
    }
}

/// The end of the pipe the SIGINT handler writes to.
static INTERRUPTED: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_interrupt(_: libc::c_int) {
    // SAFETY: write is async-signal-safe.
    unsafe { libc::write(INTERRUPTED.load(Ordering::SeqCst), [1u8].as_ptr().cast(), 1) };
}

/// Tells the scenario's host, each time the process is interrupted, and waits until it answered.
fn tell_interrupts(interrupted: PathBuf) {
    let mut fds = [0; 2];
    // SAFETY: pipe fills the two descriptors it is given.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return;
    }
    INTERRUPTED.store(fds[1], Ordering::SeqCst);
    // SAFETY: the handler only calls async-signal-safe functions.
    unsafe { libc::signal(libc::SIGINT, on_interrupt as libc::sighandler_t) };
    // SAFETY: the descriptor is the pipe's read end, which nothing else owns.
    let mut signals = unsafe { std::fs::File::from_raw_fd(fds[0]) };
    std::thread::spawn(move || {
        while signals.read_exact(&mut [0]).is_ok() {
            if let Ok(mut host) = UnixStream::connect(&interrupted) {
                let _ = host.write_all(&[1]);
                let _ = host.read(&mut [0]);
            }
        }
    });
}

/// Ends this process the moment the one that started it ends, however it ends: a run killed at its
/// time limit, or by a signal, never gets to end the relays it started, which lead groups of their
/// own that the kill of the run's group does not reach. A relay of a scenario never outlives the run
/// that started it; the daemon of a scenario that restarts lives in that same run. A test names
/// another process as the one to follow in `SCENARIO_HOST_PARENT`, to end it without ending itself.
fn end_with_parent() {
    let named = std::env::var("SCENARIO_HOST_PARENT").ok().and_then(|pid| pid.parse::<libc::pid_t>().ok());
    // SAFETY: getppid takes nothing; kqueue returns a new descriptor, or -1.
    let (parent, queue) = unsafe { (named.unwrap_or_else(|| libc::getppid()), libc::kqueue()) };
    if queue < 0 {
        return;
    }
    let exit = libc::kevent {
        ident: parent as libc::uintptr_t,
        filter: libc::EVFILT_PROC,
        flags: libc::EV_ADD | libc::EV_ONESHOT,
        fflags: libc::NOTE_EXIT,
        data: 0,
        udata: std::ptr::null_mut(),
    };
    // SAFETY: one change read from `exit`, no event written.
    let watched = unsafe { libc::kevent(queue, &exit, 1, std::ptr::null_mut(), 0, std::ptr::null()) } >= 0;
    // A parent that ended before the watch took hold left this process to another one.
    // SAFETY: getppid and kill (signal 0) send nothing; _exit ends the process at once.
    let gone = || unsafe {
        match named {
            Some(pid) => libc::kill(pid, 0) != 0,
            None => libc::getppid() != parent,
        }
    };
    if !watched || gone() {
        // SAFETY: _exit ends the process at once.
        unsafe { libc::_exit(0) };
    }
    std::thread::spawn(move || {
        let mut event = std::mem::MaybeUninit::<libc::kevent>::zeroed();
        loop {
            // SAFETY: no change read, at most one event written into `event`.
            let seen = unsafe { libc::kevent(queue, std::ptr::null(), 0, event.as_mut_ptr(), 1, std::ptr::null()) };
            if seen >= 1 || (seen < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted) {
                // SAFETY: _exit ends the process at once.
                unsafe { libc::_exit(0) };
            }
        }
    });
}

fn pipe(mut from: UnixStream, mut to: UnixStream) {
    let _ = std::io::copy(&mut from, &mut to);
    let _ = to.shutdown(std::net::Shutdown::Both);
    let _ = from.shutdown(std::net::Shutdown::Both);
}

fn main() {
    // SAFETY: this process is still single-threaded; its socket is private from creation.
    unsafe { libc::umask(0o177) };
    end_with_parent();
    let mut arguments = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(socket), Some(back), Some(interrupted)) = (arguments.next(), arguments.next(), arguments.next()) else {
        eprintln!("usage: host_relay <socket> <back> <interrupted>");
        std::process::exit(2);
    };
    tell_interrupts(interrupted);
    if let Some(millis) = std::env::var("SCENARIO_HOST_SLOW_EXIT_MS").ok().and_then(|value| value.parse().ok()) {
        SLOW_EXIT_MS.store(millis, Ordering::SeqCst);
        // SAFETY: the handler only calls async-signal-safe functions.
        unsafe { libc::signal(libc::SIGTERM, exit_slowly as libc::sighandler_t) };
    }
    if let Some(millis) = std::env::var("SCENARIO_HOST_SLOW_START_MS").ok().and_then(|value| value.parse().ok()) {
        std::thread::sleep(std::time::Duration::from_millis(millis));
    }
    let Ok(listener) = UnixListener::bind(&socket) else { std::process::exit(1) };
    if std::env::var_os("SCENARIO_TEST_BOUND").is_some() {
        let _ = writeln!(std::io::stdout(), "bound");
        let _ = std::io::stdout().flush();
        let _ = std::io::stdin().read_exact(&mut [0]);
    }
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "Alondra host: socket listening");
    let _ = stdout.flush();
    for front in listener.incoming() {
        let Ok(front) = front else { continue };
        let Ok(rear) = UnixStream::connect(&back) else { continue };
        let (Ok(front_copy), Ok(rear_copy)) = (front.try_clone(), rear.try_clone()) else { continue };
        std::thread::spawn(move || pipe(front, rear));
        std::thread::spawn(move || pipe(rear_copy, front_copy));
    }
}
