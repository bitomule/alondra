// implements: github-reads
//! The command a scenario's node hands Alondra with run_command: the runner's own program, which
//! the daemon starts again in the task's worktree and which ends once the case says so, by writing
//! the file it waits for.
use std::os::unix::process::parent_id;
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

/// Whether `program` with `args` is a command of a scenario's node: this same program, told to wait.
pub fn is_one(program: &std::ffi::OsStr, args: &[&std::ffi::OsStr]) -> bool {
    std::env::current_exe().is_ok_and(|own| own == program) && args.first().is_some_and(|flag| *flag == FLAG)
}

/// Waits until `go` exists, or until the process that started this one ends: `false` then, since
/// nobody is left to write the file.
pub fn wait(go: &Path) -> bool {
    let launcher = parent_id();
    while !go.exists() {
        if launcher == 1 || parent_id() != launcher {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Called first by every program that plays cases: started as such a command, it waits for its
/// file, says so and exits; otherwise it returns at once.
pub fn serve_if_asked() {
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() != Some(FLAG) {
        return;
    }
    let go = arguments.next().expect("the file the command waits for");
    if !wait(Path::new(&go)) {
        std::process::exit(1);
    }
    println!("the case let the command end");
    std::process::exit(0);
}
