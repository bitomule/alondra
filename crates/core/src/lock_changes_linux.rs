use std::{
    ffi::CString,
    fs::File,
    io::{self, Write as _},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::net::UnixStream,
};

/// The kernel's word that a lock file was unlocked, or that a new holder wrote its name. Linux tells
/// no one of an unlock, so a thread blocks for the lock itself, gives it back and says so; inotify
/// tells of the writes. A change after `of` is kept until `wait` reads it.
pub(super) struct LockChanges {
    path: String,
    writes: OwnedFd,
    unlocked: Option<UnixStream>,
}
impl LockChanges {
    pub(super) fn of(file: &File) -> io::Result<Self> {
        let path = format!("/proc/self/fd/{}", file.as_raw_fd());
        // SAFETY: inotify_init1 takes only flags; a non-negative result is a new descriptor we own.
        let writes = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if writes < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `writes` is a fresh descriptor owned by nothing else.
        let writes = unsafe { OwnedFd::from_raw_fd(writes) };
        let watched = CString::new(path.clone())?;
        // SAFETY: the path is NUL-terminated and outlives the call.
        if unsafe { libc::inotify_add_watch(writes.as_raw_fd(), watched.as_ptr(), libc::IN_MODIFY) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { path, writes, unlocked: None })
    }

    /// A lock of its own open file, so it waits behind every holder, this process's too.
    fn blocked(&self) -> io::Result<UnixStream> {
        let file = File::open(&self.path)?;
        let (heard, mut told) = UnixStream::pair()?;
        crate::clock::spawn_named_thread(Some("home-lock".into()), move || {
            if file.lock().is_ok() {
                let _ = file.unlock();
                let _ = told.write_all(&[1]);
            }
        })?;
        Ok(heard)
    }

    pub(super) fn wait(&mut self) -> io::Result<()> {
        let unlocked = match self.unlocked.take() {
            Some(unlocked) => unlocked,
            None => self.blocked()?,
        };
        let mut waiting = [self.writes.as_raw_fd(), unlocked.as_raw_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        loop {
            // SAFETY: `waiting` holds the two entries given and outlives the call.
            if unsafe { libc::poll(waiting.as_mut_ptr(), 2, -1) } >= 0 {
                break;
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
        if waiting[0].revents != 0 {
            let mut events = [0u8; 1024];
            // SAFETY: the buffer holds the bytes it says; the descriptor does not block.
            unsafe { libc::read(self.writes.as_raw_fd(), events.as_mut_ptr().cast(), events.len()) };
        }
        if waiting[1].revents == 0 {
            self.unlocked = Some(unlocked);
        }
        Ok(())
    }
}
