use std::{
    fs::File,
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
};

/// The kernel's word that a lock file was unlocked, by whichever process held it last, or that a
/// new holder wrote its name. A change after `of` is kept until `wait` reads it.
pub(super) struct LockChanges {
    queue: OwnedFd,
}
impl LockChanges {
    pub(super) fn of(file: &File) -> io::Result<Self> {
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
    pub(super) fn wait(&mut self) -> io::Result<()> {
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
