//! The kernel's word that a file was written, replaced, made or removed.
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;

use tokio::io::unix::AsyncFd;

/// Watches files that may not exist yet, or that a program replaces instead of writing: each one
/// and its folder. After a change the files are watched anew, since one may be another file now.
pub struct FileChanges {
    queue: AsyncFd<OwnedFd>,
    _watched: Vec<File>,
}

impl FileChanges {
    pub fn of(files: &[PathBuf]) -> io::Result<Self> {
        // SAFETY: kqueue takes no arguments; a non-negative result is a new descriptor we own.
        let queue = unsafe { libc::kqueue() };
        if queue < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `queue` is a fresh descriptor owned by nothing else.
        let queue = unsafe { OwnedFd::from_raw_fd(queue) };
        let mut watched = vec![];
        for path in files.iter().map(PathBuf::as_path).chain(files.iter().filter_map(|file| file.parent())) {
            let file = match OpenOptions::new().read(true).custom_flags(libc::O_EVTONLY | libc::O_CLOEXEC).open(path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let change = libc::kevent {
                ident: file.as_raw_fd() as usize,
                filter: libc::EVFILT_VNODE,
                flags: libc::EV_ADD | libc::EV_CLEAR,
                fflags: libc::NOTE_WRITE | libc::NOTE_EXTEND | libc::NOTE_DELETE | libc::NOTE_RENAME,
                data: 0,
                udata: std::ptr::null_mut(),
            };
            // SAFETY: one change from a valid kevent, no event list.
            if unsafe { libc::kevent(queue.as_raw_fd(), &change, 1, std::ptr::null_mut(), 0, std::ptr::null()) } < 0 {
                return Err(io::Error::last_os_error());
            }
            watched.push(file);
        }
        Ok(Self { queue: AsyncFd::with_interest(queue, tokio::io::Interest::READABLE)?, _watched: watched })
    }

    /// Waits for the first change since the files were watched.
    pub async fn changed(&self) -> io::Result<()> {
        loop {
            let mut ready = self.queue.readable().await?;
            if self.fired()? {
                return Ok(());
            }
            ready.clear_ready();
        }
    }

    fn fired(&self) -> io::Result<bool> {
        let mut event = std::mem::MaybeUninit::<libc::kevent>::uninit();
        let at_once = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: room for the one event asked for, which is not read, and a timeout that outlives the call.
        match unsafe { libc::kevent(self.queue.as_raw_fd(), std::ptr::null(), 0, event.as_mut_ptr(), 1, &at_once) } {
            0 => Ok(false),
            fired if fired > 0 => Ok(true),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_file_made_written_or_replaced_is_a_change_and_nothing_else_is() {
        let folder = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*folder).unwrap();
        let file = folder.join("settings.json");
        let quiet = FileChanges::of(std::slice::from_ref(&file)).unwrap();
        assert!(!quiet.fired().unwrap(), "nothing changed yet");
        std::fs::write(&file, "made").unwrap();
        quiet.changed().await.unwrap();

        let written = FileChanges::of(std::slice::from_ref(&file)).unwrap();
        std::fs::write(&file, "written").unwrap();
        written.changed().await.unwrap();

        let replaced = FileChanges::of(std::slice::from_ref(&file)).unwrap();
        std::fs::write(folder.join("next"), "replaced").unwrap();
        std::fs::rename(folder.join("next"), &file).unwrap();
        replaced.changed().await.unwrap();
        assert!(!FileChanges::of(&[file]).unwrap().fired().unwrap());
    }
}
