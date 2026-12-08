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

fn survivors(processes: &[alondra_process_group::Member]) -> Vec<String> {
    processes.iter().filter(|process| alondra_process_group::alive(process).unwrap()).map(ToString::to_string).collect()
}

/// A process that leads its own group and holds the lock of a host of `root`, as an SDK host does,
/// without being one.
fn stand_in_host(root: &HostRoot) -> (std::process::Child, Vec<alondra_process_group::Member>) {
    use std::os::unix::process::CommandExt;
    let folder = root.join("h").join("sdk-left");
    std::fs::create_dir_all(&folder).unwrap();
    let lock = folder.join("host.lock");
    let mut holder = std::process::Command::new("/bin/sh")
        .args(["-c", "exec 9>\"$0\"; echo held; while :; do read -r _; done"])
        .arg(&lock)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .process_group(0)
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(holder.stdout.as_mut().unwrap()), &mut line).unwrap();
    assert_eq!(line.trim(), "held");
    let processes = alondra_process_group::members(holder.id() as i32).unwrap();
    (holder, processes)
}

// spec: legacy.all-tests/no-real-host-test-is-left
#[test]
fn a_test_that_leaves_a_host_running_fails_and_the_host_ends_with_it() {
    let root = HostRoot::new();
    let (mut holder, processes) = stand_in_host(&root);

    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(root))).unwrap_err();

    let message = failure.downcast_ref::<String>().unwrap();
    assert!(message.starts_with("the test left SDK hosts running: sdk-"), "{message}");
    assert!(message.contains("command: ") && message.contains("; parent: ") && message.contains("holds host.lock as descriptor "), "the host left running says which process it was: {message}");
    assert!(!message.contains("descriptor ?") && !message.contains("command: ?"), "{message}");
    holder.wait().unwrap();
    assert_eq!(survivors(&processes), Vec::<String>::new(), "the host's group ended with the test");
}

// spec: legacy.all-tests/no-real-host-test-is-left
#[test]
fn a_reaper_whose_pipe_closes_while_its_parent_still_lives_ends_the_hosts_and_their_folder() {
    let mut root = HostRoot::new();
    let (mut holder, processes) = stand_in_host(&root);
    let folder = root.to_path_buf();

    root.close_reaper_pipe();

    holder.wait().unwrap();
    assert_eq!(survivors(&processes), Vec::<String>::new(), "the reaper killed the host's group");
    assert!(!folder.parent().unwrap().exists(), "the reaper removed the hosts' folder");
}

#[test]
#[ignore = "started by a_test_process_killed_mid_test_leaves_no_host_and_no_folder"]
fn a_test_process_holding_a_stand_in_host() {
    let root = HostRoot::new();
    let (holder, _) = stand_in_host(&root);
    println!("\nholding {} {}", holder.id(), root.display());
    loop {
        std::thread::park();
    }
}

// spec: legacy.all-tests/no-real-host-test-is-left
#[test]
fn a_test_process_killed_mid_test_leaves_no_host_and_no_folder() {
    use std::io::{BufRead, Read};
    let mut owner = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "--nocapture", "host_fixtures_tests::a_test_process_holding_a_stand_in_host"])
        .env("RUST_TEST_THREADS", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut errors = owner.stderr.take().unwrap();
    let holding = std::io::BufReader::new(owner.stdout.take().unwrap()).lines().map_while(Result::ok)
        .find_map(|line| line.strip_prefix("holding ").map(str::to_owned))
        .unwrap_or_else(|| panic!("the test process ended without announcing its host: {:?}", owner.wait()));
    let (group, root) = holding.split_once(' ').unwrap();
    let processes = alondra_process_group::members(group.parse().unwrap()).unwrap();
    assert!(!processes.is_empty(), "the host runs");

    owner.kill().unwrap();
    owner.wait().unwrap();

    let mut said = String::new();
    errors.read_to_string(&mut said).unwrap();
    assert_eq!(survivors(&processes), Vec::<String>::new(), "the reaper killed the host's group: {said}");
    assert!(!std::path::Path::new(root).parent().unwrap().exists(), "the reaper removed the hosts' folder: {said}");
}
