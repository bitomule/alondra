// implements: github-reads
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use alondra_scenarios::fake_command;

use crate::test_support;

const ROLE: &str = "SCENARIO_FAKE_COMMAND_ROLE";
const GO: &str = "SCENARIO_FAKE_COMMAND_GO";
const HELPER: &str = "fake_command::plays_a_launcher_or_its_command";

fn helper(role: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().expect("the test knows its own program"));
    command.args(["--exact", HELPER, "--nocapture"]).env(ROLE, role);
    command
}

#[test]
fn plays_a_launcher_or_its_command() {
    match std::env::var(ROLE).as_deref() {
        Ok("launcher") => {
            let mut command = helper("command").stdout(Stdio::inherit()).spawn().expect("the command starts");
            let mut ready = String::new();
            std::io::stdin().read_to_string(&mut ready).expect("the test says when to leave");
            drop(command.try_wait());
        }
        Ok("command") => {
            println!("command waiting");
            let go = PathBuf::from(std::env::var_os(GO).expect("the file the command waits for"));
            println!("command released: {}", fake_command::wait(&go));
        }
        _ => {}
    }
}

#[test]
fn a_command_ends_when_the_process_that_started_it_does() {
    let directory = test_support::Directory::new();
    std::fs::create_dir_all(&*directory).expect("the folder");
    let go = directory.join("go");
    let mut launcher = helper("launcher")
        .env(GO, &go)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the launcher starts");
    let mut output = std::io::BufReader::new(launcher.stdout.take().expect("piped"));
    let mut text = String::new();
    while !text.contains("command waiting") {
        assert_ne!(std::io::BufRead::read_line(&mut output, &mut text).expect("read"), 0, "{text}");
    }
    drop(launcher.stdin.take());
    launcher.wait().expect("the launcher ends");
    let (ended, end) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let read = output.read_to_string(&mut text);
        let _ = ended.send(());
        read.map(|_| text)
    });
    let orphan_ended = end.recv_timeout(std::time::Duration::from_secs(60)).is_ok();
    std::fs::write(&go, "").expect("releases a command that is still waiting");
    let text = reader.join().expect("the reader ends").expect("the command's output is read");
    assert!(orphan_ended, "the command outlived the process that started it");
    assert!(text.contains("command released: false"), "{text}");
}
