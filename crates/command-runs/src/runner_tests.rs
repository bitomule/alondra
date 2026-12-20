use super::*;
use crate::test_support::Directory;
use std::sync::mpsc;

/// The test binary run again as `name`, one of the helpers below.
pub(crate) fn helper(name: &str) -> Vec<String> {
    vec![std::env::current_exe().unwrap().display().to_string(), "--ignored".into(), "--exact".into(), "--nocapture".into(), format!("runner::tests::{name}")]
}

fn spec(dir: &Directory, arguments: Vec<String>, limit: Duration) -> Spec {
    Spec { dir: dir.to_path_buf(), output: dir.join(".scratch/runs/t-1-run-1/1.log"), shown: ".scratch/runs/t-1-run-1/1.log".into(), arguments, limit }
}

fn run(dir: &Directory, arguments: Vec<String>, limit: Duration) -> CommandEnd {
    let (sender, ended) = mpsc::channel();
    start(spec(dir, arguments, limit), move |end| sender.send(end).unwrap()).expect("the command starts");
    ended.recv().expect("the command reports its end")
}

fn fixture() -> Directory {
    let dir = Directory::new();
    fs::create_dir_all(&*dir).unwrap();
    dir
}

fn is_running(pid: i32) -> bool {
    alondra_process_group::process(pid).unwrap().is_some_and(|process| !process.zombie)
}

#[test]
#[ignore = "run by the tests below as a command"]
fn prints_and_passes() {
    println!("every test passed");
}

#[test]
#[ignore = "run by the tests below as a command"]
fn prints_5000_lines_and_fails() {
    for line in 1..=5000 {
        println!("line {line} of what the suite printed");
    }
    std::process::exit(3);
}

#[test]
#[ignore = "run by the tests below as a command"]
fn waits_until_it_is_stopped() {
    std::thread::sleep(Duration::from_secs(600));
}

#[test]
#[ignore = "run by the tests below as a command"]
fn passes_once_told_to_go() {
    while !std::path::Path::new("go").exists() {
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("every test passed");
}

#[test]
#[ignore = "run by the tests below as a command"]
fn starts_a_child_and_waits() {
    let child = std::process::Command::new(std::env::current_exe().unwrap()).args(&helper("waits_until_it_is_stopped")[1..]).spawn().unwrap();
    fs::write("child", child.id().to_string()).unwrap();
    std::thread::sleep(Duration::from_secs(600));
}

// spec: command-runs/run-and-wake/command-passes [unit]
#[test]
fn a_command_that_ends_well_reports_exit_0_the_end_of_its_output_and_where_the_rest_is() {
    let dir = fixture();

    let end = run(&dir, helper("prints_and_passes"), Duration::from_secs(600));

    let CommandEnd::Exited { code, tail, output, .. } = end else { panic!("{end:?}") };
    assert_eq!(code, 0);
    assert!(tail.contains("every test passed"), "{tail}");
    assert_eq!(output, ".scratch/runs/t-1-run-1/1.log");
    assert!(fs::read_to_string(dir.join(&output)).unwrap().contains("every test passed"));
}

// spec: command-runs/run-and-wake/command-fails [unit]
#[test]
fn a_command_that_fails_reports_its_code_its_last_200_lines_and_keeps_its_whole_output() {
    let dir = fixture();

    let end = run(&dir, helper("prints_5000_lines_and_fails"), Duration::from_secs(600));

    let CommandEnd::Exited { code, tail, output, .. } = end else { panic!("{end:?}") };
    assert_eq!(code, 3);
    let lines: Vec<&str> = tail.lines().collect();
    assert_eq!(lines.len(), 200, "{tail}");
    assert_eq!(lines.first(), Some(&"line 4801 of what the suite printed"));
    assert_eq!(lines.last(), Some(&"line 5000 of what the suite printed"));
    assert!(tail.len() <= alondra_domain_model::command_runs::TAIL_BYTES);
    let whole = fs::read_to_string(dir.join(output)).unwrap();
    assert!(whole.contains("line 1 of what the suite printed\n") && whole.contains("line 5000 of what the suite printed\n"));
}

#[test]
fn the_end_of_an_output_longer_than_16_kb_is_cut_to_its_last_16_kb() {
    let long = format!("{}\nlast line\n", "x".repeat(40_000));

    let kept = tail(long.as_bytes());

    assert_eq!(kept.len(), alondra_domain_model::command_runs::TAIL_BYTES);
    assert!(kept.ends_with("x\nlast line"), "{}", &kept[kept.len() - 20..]);
}

// spec: command-runs/run-and-wake/time-limit [unit]
#[test]
fn a_command_still_running_at_its_time_limit_is_stopped_with_every_process_it_started() {
    let dir = fixture();
    let (sender, ended) = mpsc::channel();
    let limit = Duration::from_secs(30 * 60);
    let before = clock::instant();
    let running = start(spec(&dir, helper("starts_a_child_and_waits"), limit), move |end| sender.send(end).unwrap()).unwrap();
    let child = wait_for_child(&dir);
    assert!(!running.expired(before + limit - Duration::from_secs(1)), "a command within its time limit keeps running");
    assert!(running.expired(clock::instant() + limit));

    running.time_out();

    let end = ended.recv().unwrap();
    assert!(matches!(end, CommandEnd::TimedOut { .. }), "{end:?}");
    assert!(!running.expired(clock::instant() + limit), "a command is stopped at its time limit once");
    assert!(!is_running(running.pid()));
    assert!(!is_running(child), "the process the command started still runs");
}

// spec: command-runs/run-and-wake/cannot-start [unit]
#[test]
fn a_program_that_does_not_exist_cannot_start_and_says_why() {
    let dir = fixture();

    let missing = dir.join("no-such-program").display().to_string();

    let end = start(spec(&dir, vec![missing], Duration::from_secs(60)), |_| {}).unwrap_err();

    let CommandEnd::CannotStart { reason } = end else { panic!("{end:?}") };
    assert!(reason.contains("No such file"), "{reason}");
}

// spec: command-runs/run-and-wake/task-closed-stops-commands [unit]
#[test]
fn stopping_a_command_stops_every_process_it_started() {
    let dir = fixture();
    let (sender, ended) = mpsc::channel();
    let running = start(spec(&dir, helper("starts_a_child_and_waits"), Duration::from_secs(600)), move |end| sender.send(end).unwrap()).unwrap();
    let child = wait_for_child(&dir);

    running.stop();

    assert!(matches!(ended.recv().unwrap(), CommandEnd::Exited { .. }));
    assert!(!is_running(running.pid()));
    assert!(!is_running(child), "the process the command started still runs");
}

// spec: command-runs/run-and-wake/alondra-restarts [unit]
#[test]
fn a_later_run_of_alondra_stops_what_an_earlier_one_recorded() {
    let dir = fixture();
    let running = start(spec(&dir, helper("starts_a_child_and_waits"), Duration::from_secs(600)), |_| {}).unwrap();
    let child = wait_for_child(&dir);
    let recorded = dir.join("1.pid");
    running.record(&recorded).unwrap();

    stop_recorded(&recorded);

    assert!(!is_running(running.pid()));
    assert!(!is_running(child));
}

/// The process the helper started, once it wrote it.
pub(crate) fn wait_for_child(dir: &Directory) -> i32 {
    let (sender, written) = mpsc::channel();
    let path = dir.join("child");
    std::thread::spawn(move || loop {
        if let Some(pid) = fs::read_to_string(&path).ok().and_then(|text| text.parse::<i32>().ok()) {
            let _ = sender.send(pid);
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    });
    written.recv_timeout(Duration::from_secs(120)).expect("the command never started its child")
}

// spec: command-runs/boundary/depends-only-on-task-flow [unit]
#[test]
fn command_runs_depend_only_on_the_task_flow() {
    const BOUNDARY: &str = include_str!("../../../specs/command-runs/boundary.toml");
    const BUILD: &str = include_str!("../BUILD.bazel");
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, [r#"["task-flow"]"#]);
    let list = |name: &str| -> Vec<&str> {
        let rest = BUILD.split(&format!("\n{name} = [")).nth(1).unwrap_or_default();
        rest.split(']').next().unwrap_or_default().lines().map(str::trim).filter(|line| !line.is_empty()).collect()
    };
    assert_eq!(list("WORKSPACE_DEPS"), [
        r#""//crates/domain-model:domain_model","#,
        r#""//crates/engine-ports:engine_ports","#,
        r#""//crates/foundation:foundation","#,
        r#""//crates/process-group:process_group","#,
    ], "it reads and records the task flow's state, and runs processes; nothing else of Alondra");
    assert_eq!(list("TEST_DEPS"), [r#""//crates/domain-rules:domain_rules","#], "its tests build the state with the task flow's own rules");
    let named = BUILD.lines().map(str::trim).filter(|line| line.starts_with("\"//crates/")).count();
    assert_eq!(named, 5, "no crate of Alondra outside those two lists");
}
