//! The command a scenario's node hands Alondra with run_command: the runner's own program, which
//! the daemon starts again in the task's worktree and which ends once the case says so, by writing
//! the file it waits for.
use std::path::Path;
use std::time::Duration;

const FLAG: &str = "--scenario-command";

/// The program and arguments of a command that ends once `go` exists.
pub fn arguments(go: &Path) -> Vec<String> {
    vec![program(), FLAG.into(), go.display().to_string()]
}

/// The program that plays the cases.
pub fn program() -> String {
    std::env::current_exe().expect("the runner knows its own program").display().to_string()
}

/// Called first by every program that plays cases: started as such a command, it waits for its
/// file, says so and exits; otherwise it returns at once.
pub fn serve_if_asked() {
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() != Some(FLAG) {
        return;
    }
    let go = arguments.next().expect("the file the command waits for");
    while !Path::new(&go).exists() {
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("the case let the command end");
    std::process::exit(0);
}
