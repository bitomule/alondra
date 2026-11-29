use crate::host_fixtures::*;

// 21 November: a test that ended while another test of its binary started a host took the child
// forked for that host, which held the lock of a host of the first test until it ran its own
// program, for a host it left running: it killed it, and the other test waited for a host that
// was gone. A child of this process that still runs this program is no host of a test's folder.
#[test]
fn a_child_forked_for_another_tests_host_is_no_host_of_this_folder() {
    let root = HostRoot::new();
    let folder = root.join("h").join("sdk-left");
    std::fs::create_dir_all(&folder).unwrap();
    let lock = std::fs::File::create(folder.join("host.lock")).unwrap();
    let (mut ready, written) = std::os::unix::net::UnixStream::pair().unwrap();
    // SAFETY: the child only calls functions that are safe after a fork in a process with
    // threads: it leads a group of its own, says so, and waits for the signal that ends it.
    let child = unsafe { libc::fork() };
    assert!(child >= 0, "fork: {}", std::io::Error::last_os_error());
    if child == 0 {
        unsafe {
            libc::setpgid(0, 0);
            libc::write(std::os::fd::AsRawFd::as_raw_fd(&written), b"x".as_ptr().cast(), 1);
            loop {
                libc::pause();
            }
        }
    }
    drop(written);
    let mut byte = [0u8; 1];
    std::io::Read::read_exact(&mut ready, &mut byte).unwrap();
    let killed = root.kill_hosts();
    unsafe { libc::kill(child, libc::SIGKILL) };
    let mut status = 0;
    assert_eq!(unsafe { libc::waitpid(child, &mut status, 0) }, child);
    drop(lock);
    assert_eq!(killed, Vec::<String>::new(), "the fork holds the lock only as a copy of this process");
}
