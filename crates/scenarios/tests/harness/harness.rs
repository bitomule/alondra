//! The harness tests itself: it sees a failure and names it, it runs a scenario twice to the same
//! bytes, and nothing it runs reaches a real service.

use crate::test_support;
use alondra_scenarios::{Outcome, Scenario, ScenarioError, checkpoint, run, run_with};

const SMALL: &str = r#"
name = "a request and its task"
max_virtual = "1h"

[[step]]
do = "request"
text = "Export the report"
task = "t1"
title = "Add the export"

[[step]]
do = "checkpoint"
name = "asked"
screens = ["home", "task:t1"]
pushes = true
"#;

fn scenario(text: &str) -> Scenario {
    Scenario::parse(text).expect("the scenario is valid")
}

#[test]
fn the_relay_socket_is_private_from_the_moment_it_is_bound() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::{fs::PermissionsExt, process::CommandExt};
    use std::process::{Child, Command, Stdio};

    struct OwnedChild(Child);
    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let directory = crate::test_support::Directory::for_unix_socket();
    std::fs::create_dir_all(&*directory).unwrap();
    let socket = directory.join("s");
    let mut command = Command::new(std::env::var_os("SCENARIO_HOST_RELAY").unwrap());
    command.arg(&socket).arg(directory.join("b")).arg(directory.join("i")).env("SCENARIO_TEST_BOUND", "1").stdin(Stdio::piped()).stdout(Stdio::piped());
    // SAFETY: only the forked test child changes its umask before exec.
    unsafe { command.pre_exec(|| { libc::umask(0o022); Ok(()) }); }
    let mut child = OwnedChild(command.spawn().unwrap());
    let mut line = String::new();
    BufReader::new(child.0.stdout.take().unwrap()).read_line(&mut line).unwrap();
    assert_eq!(line, "bound\n");
    assert_eq!(std::fs::symlink_metadata(socket).unwrap().permissions().mode() & 0o777, 0o600);
}

fn recorded() -> Outcome {
    run(&scenario(SMALL), None).expect("the scenario runs")
}

#[test]
fn a_checkpoint_reads_each_screen_by_client_and_language() {
    let outcome = recorded();
    let (name, files) = &outcome.checkpoints[0];
    assert_eq!(name, "asked");
    let names: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "home.ios.en.json", "home.ios.es.json", "home.tui.en.json", "home.tui.es.json", "pushes.json",
            "task-t1.ios.en.json", "task-t1.ios.es.json", "task-t1.tui.en.json", "task-t1.tui.es.json",
        ]
    );
}

#[test]
fn the_same_scenario_twice_reads_the_same_bytes() {
    let (first, second) = (recorded(), recorded());
    assert_eq!(first.checkpoints, second.checkpoints);
}

#[test]
fn a_view_that_changed_is_a_checkpoint_diff_naming_the_screen_client_and_language() {
    let outcome = recorded();
    let case = tempfile::tempdir().unwrap();
    let (name, files) = &outcome.checkpoints[0];
    checkpoint::write(case.path(), name, files).unwrap();
    if let Err(error) = run(&scenario(SMALL), Some(case.path())) {
        panic!("the recorded checkpoint differs: {error}");
    }
    let file = case.path().join("checkpoints/asked/home.ios.es.json");
    let tampered = std::fs::read_to_string(&file).unwrap().replacen("\"view\": \"home\"", "\"view\": \"changed\"", 1);
    assert!(tampered.contains("changed"), "the accepted file has no view key to change");
    std::fs::write(&file, tampered).unwrap();
    match run(&scenario(SMALL), Some(case.path())) {
        Err(ScenarioError::CheckpointDiff { checkpoint, differences, .. }) => {
            assert_eq!(checkpoint, "asked");
            assert_eq!(differences.keys().map(String::as_str).collect::<Vec<_>>(), ["home.ios.es.json"]);
        }
        other => panic!("expected a checkpoint diff, found {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_checkpoint_nobody_accepted_is_a_diff() {
    let case = tempfile::tempdir().unwrap();
    assert!(matches!(run(&scenario(SMALL), Some(case.path())), Err(ScenarioError::CheckpointDiff { .. })));
}

#[test]
fn a_checkpoint_diff_names_what_the_daemon_logged_before_it() {
    let case = tempfile::tempdir().unwrap();
    let result = run_with(&scenario(SMALL), Some(case.path()), |_| alondra_core::run_log::line(format_args!("closing t1 failed, trying again in 10 s: the worktree could not be released")));
    match result {
        Err(ScenarioError::CheckpointDiff { daemon_log, .. }) => {
            assert!(daemon_log.iter().any(|line| line.contains("closing t1 failed, trying again in 10 s")), "{daemon_log:?}");
        }
        other => panic!("expected a checkpoint diff, found {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_run_records_only_its_own_daemon_log() {
    let case = tempfile::tempdir().unwrap();
    let first = run_with(&scenario(SMALL), Some(case.path()), |_| alondra_core::run_log::line(format_args!("only the first run logged this")));
    let second = run_with(&scenario(SMALL), Some(case.path()), |_| {});
    for (result, expected) in [(first, true), (second, false)] {
        let Err(ScenarioError::CheckpointDiff { daemon_log, .. }) = result else { panic!("expected a checkpoint diff") };
        assert_eq!(daemon_log.iter().any(|line| line.contains("only the first run logged this")), expected);
    }
}

#[test]
fn an_assertion_of_the_case_that_fails_is_reported_with_what_it_expected() {
    let text = format!("{SMALL}\n[[step.expect]]\ncheck = \"gh_calls\"\ncalls = [\"merge 9\"]\n");
    match run(&scenario(&text), None) {
        Err(ScenarioError::ExpectFailed { checkpoint, expected, actual }) => {
            assert_eq!((checkpoint.as_str(), expected.as_str(), actual.as_str()), ("asked", "[\"merge 9\"]", "[]"));
        }
        other => panic!("expected a failed assertion, found {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_daemon_that_does_not_settle_inside_the_time_given_is_no_rest() {
    let text = SMALL.replace("[[step]]\ndo = \"checkpoint\"", "[[step]]\ndo = \"rest\"\nmax = \"5s\"\n\n[[step]]\ndo = \"checkpoint\"");
    assert!(matches!(run(&scenario(&text), None), Err(ScenarioError::NoRest { .. })));
}

#[test]
fn a_press_on_a_card_that_is_not_there_names_the_view_it_looked_in() {
    let text = SMALL.replace("[[step]]\ndo = \"checkpoint\"", "[[step]]\ndo = \"press\"\npresentation = \"d1\"\naction = \"merge\"\n\n[[step]]\ndo = \"checkpoint\"");
    match run(&scenario(&text), None) {
        Err(ScenarioError::ActionMissing { presentation, action, view }) => {
            assert_eq!((presentation.as_str(), action.as_str()), ("d1", "merge"));
            assert!(view.contains("\"view\": \"home\""), "{view}");
        }
        other => panic!("expected a missing action, found {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_scenario_that_is_not_valid_never_starts() {
    assert!(matches!(Scenario::parse("name = \"x\"\nmax_virtual = \"1h\"\n[[step]]\ndo = \"fly\""), Err(ScenarioError::Invalid(_))));
}

#[test]
fn a_process_run_through_the_launcher_is_a_leak() {
    let result = run_with(&scenario(SMALL), None, |probe| {
        let launcher = probe.launcher;
        let state = tempfile::tempdir().unwrap();
        let bootstrap = tempfile::tempfile().unwrap();
        let spawn = alondra_agent_runtime::owned_host::HostSpawn {
            executable: std::path::Path::new("/usr/bin/true"),
            artifact: std::path::Path::new("/usr/bin/true"),
            state_dir: state.path(),
            environment: &Default::default(),
            confinement: None,
            stdin: bootstrap,
        };
        assert!(launcher.get().spawn(spawn).is_err(), "a host starts only from a daemon's bootstrap");
        let run = alondra_agent_runtime::owned_host::ProbeRun { command: alondra_foundation::outside::Command::new("/usr/bin/true"), input: Vec::new(), timeout: None };
        assert!(launcher.get().run(run).is_err());
    });
    match result {
        Err(ScenarioError::Leak(what)) => assert_eq!(what, "process /usr/bin/true"),
        other => panic!("expected a leak, found {:?}", other.map(|_| ())),
    }
}

const DELIVERED: &str = r#"
name = "a delivery waits for the user"
max_virtual = "1h"

[[step]]
do = "request"
text = "Export the report"
task = "t1"
title = "Add the export"

[[step]]
do = "node"
task = "t1"

[[step]]
do = "github"
event = "open_pr"
number = 7
head = "export"
base = "main"

[[step]]
do = "register_pr"
task = "t1"
number = 7

[[step]]
do = "present"
task = "t1"
id = "d1"
prs = [7]
body = "The export is ready"

[[step]]
do = "rest"
max = "1m"

[[step]]
do = "checkpoint"
name = "delivered"
screens = ["home"]
"#;

fn delivered(checkpoint_lines: &str) -> Result<Outcome, ScenarioError> {
    run(&scenario(&format!("{DELIVERED}{checkpoint_lines}")), None)
}

#[test]
fn the_pushes_a_phone_received_are_in_the_checkpoint_that_asks_for_them() {
    let outcome = delivered("pushes = true\n").expect("the scenario runs");
    let (_, files) = &outcome.checkpoints[0];
    let raw = files.get("pushes.json").unwrap_or_else(|| panic!("pushes.json is missing from checkpoint: {files:#?}"));
    let pushes: serde_json::Value = serde_json::from_str(raw).unwrap_or_else(|error| panic!("invalid pushes.json: {error}; contents: {raw}"));
    let alerts: Vec<&serde_json::Value> = pushes.as_array().unwrap().iter().filter(|push| push["delivery"] == "alert").collect();
    assert_eq!(alerts.len(), 1, "{pushes}");
    assert_eq!(alerts[0]["device"], "<phone>");
    assert_eq!(alerts[0]["payload"]["alondra"]["card"], "d1");
}

#[test]
fn an_alert_the_phone_received_fails_a_check_that_there_was_none() {
    let lines = "pushes = true\n\n[[step.expect]]\ncheck = \"no_pushes\"\ndelivery = \"alert\"\n";
    match delivered(lines) {
        Err(ScenarioError::ExpectFailed { checkpoint, expected, actual }) => {
            assert_eq!(checkpoint, "delivered");
            assert_eq!(expected, "no alert push");
            assert!(actual.contains("alert"), "{actual}");
        }
        other => panic!("expected a failed assertion, found {:?}", other.map(|_| ())),
    }
}

#[test]
fn the_start_problem_budget_counts_reads_and_rejects_an_empty_fixture() {
    let budget = "\n[[step.expect]]\ncheck = \"start_problem_reads\"\nmax_passes = 0\n";
    let two_tasks = DELIVERED.replace("do = \"node\"", "do = \"task\"\nid = \"t2\"\ntitle = \"Another export\"\n\n[[step]]\ndo = \"node\"");
    match run(&scenario(&format!("{two_tasks}{budget}")), None) {
        Err(ScenarioError::ExpectFailed { expected, actual, .. }) => {
            assert_eq!(expected, "at most 0 card reads per start-problem pass");
            assert!(actual.contains("tasks=2"), "{actual}");
        }
        other => panic!("expected a failed work budget, found {:?}", other.map(|_| ())),
    }
    match run(&scenario(&format!("{SMALL}{budget}")), None) {
        Err(ScenarioError::ExpectFailed { expected, .. }) => {
            assert_eq!(expected, "multiple open tasks and nonempty card history");
        }
        other => panic!("expected an insufficient fixture, found {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_badge_the_phone_never_got_fails_a_check_on_it() {
    let lines = "pushes = true\n\n[[step.expect]]\ncheck = \"badge\"\ncount = 0\n";
    match delivered(lines) {
        Err(ScenarioError::ExpectFailed { expected, actual, .. }) => {
            assert_eq!((expected.as_str(), actual.as_str()), ("the icon badge set to 0", "None"));
        }
        other => panic!("expected a failed assertion, found {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_check_on_pushes_needs_the_checkpoint_to_read_them() {
    let lines = "\n[[step.expect]]\ncheck = \"no_pushes\"\n";
    assert!(matches!(delivered(lines), Err(ScenarioError::Invalid(_))));
}

/// Virtual time moves only when a step moves it: reading the views of a checkpoint over HTTP lets
/// no daemon timer jump the clock, so a checkpoint keeps the exact instant of what happened. The
/// scenario starts once the daemon checked its accounts and sampled the Mac after it, 10 s in.
#[test]
fn a_checkpoint_keeps_the_instants_the_steps_set() {
    let text = format!("{SMALL}
[[step]]
do = \"advance\"
by = \"25m\"

[[step]]
do = \"task\"
id = \"t2\"
title = \"Add the summary\"

[[step]]
do = \"checkpoint\"
name = \"later\"
screens = [\"task:t2\"]
");
    let outcome = run(&scenario(&text), None).expect("the scenario runs");
    let read = |checkpoint: usize, file: &str| outcome.checkpoints[checkpoint].1[file].clone();
    assert!(read(0, "task-t1.ios.en.json").contains("\"2026-11-15T09:00:10.000+00:00\""), "{}", read(0, "task-t1.ios.en.json"));
    assert!(read(1, "task-t2.ios.en.json").contains("\"2026-11-15T09:25:10.000+00:00\""), "{}", read(1, "task-t2.ios.en.json"));
}

/// A host takes real time to exit once the daemon stops it, while virtual time waits: the daemon
/// closes the host of a task that rests after its turn, and whatever that closing takes in real
/// time, it lands at the instant that started it, so what comes after keeps its instant.
#[test]
fn a_host_slow_to_exit_moves_no_instant() {
    let text = r#"
name = "a resting node whose host closes"
max_virtual = "1h"

[[step]]
do = "request"
text = "Export the report"
task = "t1"
title = "Add the export"

[[step]]
do = "node"
task = "t1"

[[step]]
do = "login_expired"
account = "default"

[[step]]
do = "turn_end"
task = "t1"

[[step]]
do = "rest"
max = "10m"

[[step]]
do = "task"
id = "t2"
title = "Add the summary"

[[step]]
do = "checkpoint"
name = "after-the-rest"
screens = ["task:t2"]
"#;
    let at_once = run(&scenario(text), None).expect("the scenario runs");
    let slowly = alondra_scenarios::runner::run_with_slow_host_exits(&scenario(text), std::time::Duration::from_millis(400)).expect("the scenario runs");
    assert_eq!(at_once.checkpoints, slowly.checkpoints);
}

/// The commands and probes the daemon runs around a host take real time too, which virtual time
/// never waits for: a probe that takes a second leaves every instant where a probe that takes none
/// leaves it.
#[test]
fn a_slow_probe_moves_no_instant() {
    let text = r#"
name = "a resting node whose host closes"
max_virtual = "1h"

[[step]]
do = "request"
text = "Export the report"
task = "t1"
title = "Add the export"

[[step]]
do = "node"
task = "t1"

[[step]]
do = "login_expired"
account = "default"

[[step]]
do = "turn_end"
task = "t1"

[[step]]
do = "rest"
max = "10m"

[[step]]
do = "task"
id = "t2"
title = "Add the summary"

[[step]]
do = "checkpoint"
name = "after-the-rest"
screens = ["task:t2"]
"#;
    let at_once = run(&scenario(text), None).expect("the scenario runs");
    let slowly = alondra_scenarios::runner::run_with_slow_probes(&scenario(text), std::time::Duration::from_millis(1500)).expect("the scenario runs");
    assert_eq!(at_once.checkpoints, slowly.checkpoints);
}

/// A blocking job of the daemon that a loaded Mac schedules late: virtual time never waits for a
/// job nobody told it about, so a job that starts after the step that woke it reads the clock, and
/// commits, at the instant of a later step. The daemon's jobs count as work from the moment they are
/// submitted, so the instants stay where a job that starts at once leaves them.
#[test]
fn a_probe_that_starts_late_moves_no_instant() {
    let text = r#"
name = "a resting node whose host closes"
max_virtual = "1h"

[[step]]
do = "request"
text = "Export the report"
task = "t1"
title = "Add the export"

[[step]]
do = "node"
task = "t1"

[[step]]
do = "login_expired"
account = "default"

[[step]]
do = "turn_end"
task = "t1"

[[step]]
do = "rest"
max = "10m"

[[step]]
do = "task"
id = "t2"
title = "Add the summary"

[[step]]
do = "checkpoint"
name = "after-the-rest"
screens = ["task:t2"]
"#;
    let at_once = run(&scenario(text), None).expect("the scenario runs");
    let late = alondra_scenarios::runner::run_with_late_probes(&scenario(text), std::time::Duration::from_millis(1500)).expect("the scenario runs");
    assert_eq!(at_once.checkpoints, late.checkpoints);
}

/// The daemon waits a sampling period after its first sample of the Mac to take the second, and the
/// scenario starts once it did. A first sample a loaded Mac takes late must not make that period
/// start at a later instant: the scenario starts at the same instant as with a sample taken at once.
#[test]
fn a_first_sample_of_the_mac_taken_late_moves_no_instant() {
    let text = r#"
name = "a task read right after the daemon started"
max_virtual = "1h"

[[step]]
do = "request"
text = "Export the report"
task = "t1"
title = "Add the export"

[[step]]
do = "checkpoint"
name = "started"
screens = ["task:t1"]
"#;
    let at_once = run(&scenario(text), None).expect("the scenario runs");
    let late = alondra_scenarios::runner::run_with_slow_first_sample(&scenario(text), std::time::Duration::from_millis(1500)).expect("the scenario runs");
    assert_eq!(at_once.checkpoints, late.checkpoints);
}

/// The hosts a transcript plays answer no probe of an account, so the daemon's first look finds none
/// signed in and says so. That happens before the phone of the scenario is there, however late a
/// loaded Mac runs that look: its pushes never depend on which of the two came first.
#[test]
fn a_first_look_at_the_accounts_that_ends_late_leaves_the_pushes_of_a_transcript_as_they_were() {
    let case = tempfile::tempdir().unwrap();
    std::fs::create_dir(case.path().join("transcripts")).unwrap();
    let header = r#"{"type": "transcript_start", "provider": "claude", "protocol_version": 1, "sdk_version": "0.3.0", "model": "demo-model", "captured_at": "2026-11-16", "scenario": "harness", "origin": "written", "reports_state": true}"#;
    let start = r#"{"type": "expect_outbound", "frame": {"protocol_version": 1, "body": {"type": "command", "execution": {"conversation_id": "00000000-0000-4000-8000-000000000050"}, "action": {"type": "start", "input_id": "00000000-0000-4000-8000-000000000901", "prompt": "Add the export"}}}}"#;
    let accepted = r#"{"type": "emit_inbound", "frame": {"protocol_version": 1, "body": {"type": "receipt", "outcome": {"status": "accepted", "phase": "applied"}}}}"#;
    std::fs::write(case.path().join("transcripts/host.ndjson"), format!("{header}\n{start}\n{accepted}\n")).unwrap();
    let mut scenario = scenario(&format!("{SMALL}\n[[step]]\ndo = \"claude_node\"\ntask = \"t1\"\ntranscripts = [\"host.ndjson\"]\n"));
    scenario.case = Some(case.path().to_path_buf());
    let late = alondra_scenarios::runner::run_with_slow_probes(&scenario, std::time::Duration::from_millis(1500)).expect("the scenario runs");
    assert_eq!(late.checkpoints[0].1["pushes.json"].trim(), "[]");
}

/// 15 November: on a loaded Mac a release run failed «starting the SDK host» for a host that did
/// start, only later than the daemon's I/O timeout in real time. A host that opens its socket later
/// than that timeout still starts its node, and the scenario reads the same as with a host that
/// listens at once.
#[test]
fn a_host_slow_to_start_still_starts_its_node() {
    let text = r#"
name = "a node whose host starts late"
max_virtual = "1h"

[[step]]
do = "request"
text = "Export the report"
task = "t1"
title = "Add the export"

[[step]]
do = "node"
task = "t1"

[[step]]
do = "checkpoint"
name = "started"
screens = ["task:t1"]
"#;
    let at_once = run(&scenario(text), None).expect("the scenario runs");
    let late = alondra_scenarios::runner::run_with_slow_host_starts(&scenario(text), std::time::Duration::from_millis(1_500), 1).expect("a host that starts late starts its node");
    assert_eq!(at_once.checkpoints, late.checkpoints);
}

const UPDATE_REPLACES_HOSTS: &str = r#"
name = "an update replaces the hosts"
max_virtual = "1h"

[world]
release = "0.3.4"

[[step]]
do = "request"
text = "Export the report as CSV"
task = "t1"
title = "Add the CSV export"

[[step]]
do = "node"
task = "t1"

[[step]]
do = "rest"
max = "5m"

[[step]]
do = "update"

[[step]]
do = "rest"
max = "10m"

[[step]]
do = "checkpoint"
name = "after-the-update"
screens = ["home", "task:t1"]
"#;

/// The daemon that starts over takes its hosts over at the instant it starts, whatever real time
/// that takes: a host that starts late leaves the resumed turn's message where one that starts at
/// once leaves it, not a virtual second after.
#[test]
fn a_restarted_daemon_takes_its_hosts_over_at_the_instant_it_starts() {
    let slowly = alondra_scenarios::runner::run_with_slow_host_starts(&scenario(UPDATE_REPLACES_HOSTS), std::time::Duration::from_millis(1_500), 1).expect("the scenario runs");
    let (_, files) = &slowly.checkpoints[0];
    let task = &files["task-t1.tui.en.json"];
    assert!(task.contains("2026-11-15T09:00:40.000+00:00"), "the resumed turn's message is stamped at the update's instant: {task}");
    assert!(!task.contains("2026-11-15T09:00:41.000+00:00"), "the daemon was left to take its hosts over after a virtual second passed");
}

#[test]
fn a_scenario_that_starts_claude_and_codex_nodes_is_refused_before_anything_runs() {
    let text = format!("{SMALL}\n[[step]]\ndo = \"claude_node\"\ntask = \"t1\"\ntranscripts = [\"a.ndjson\"]\n\n[[step]]\ndo = \"codex_node\"\ntask = \"t1\"\ntranscripts = [\"b.ndjson\"]\n");
    match run(&scenario(&text), None) {
        Err(ScenarioError::Invalid(why)) => assert!(why.contains("never two"), "{why}"),
        other => panic!("expected the scenario refused, found {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_claude_node_refuses_a_transcript_of_another_provider() {
    let case = tempfile::tempdir().unwrap();
    std::fs::create_dir(case.path().join("transcripts")).unwrap();
    let header = r#"{"type": "transcript_start", "provider": "codex", "protocol_version": 1, "sdk_version": "0.163.0", "model": "demo-model", "captured_at": "2026-11-16", "scenario": "harness", "origin": "written"}"#;
    std::fs::write(case.path().join("transcripts/host.ndjson"), format!("{header}\n")).unwrap();
    let mut scenario = scenario(&format!("{SMALL}\n[[step]]\ndo = \"claude_node\"\ntask = \"t1\"\ntranscripts = [\"host.ndjson\"]\n"));
    scenario.case = Some(case.path().to_path_buf());
    match run(&scenario, None) {
        Err(ScenarioError::Invalid(why)) => assert!(why.contains("names provider `claude`, not `codex`"), "{why}"),
        other => panic!("expected the transcript refused, found {:?}", other.map(|_| ())),
    }
}

// spec: outside-world/isolation/a-leak-fails-the-scenario
#[test]
fn a_program_the_daemon_runs_is_a_leak() {
    let result = run_with(&scenario(SMALL), None, |_| {
        assert!(alondra_foundation::outside::Command::new("/usr/bin/true").status().is_err());
    });
    match result {
        Err(ScenarioError::Leak(what)) => assert_eq!(what, "process /usr/bin/true"),
        other => panic!("expected a leak, found {:?}", other.map(|_| ())),
    }
}

// spec: outside-world/isolation/a-leak-fails-the-scenario
#[test]
fn a_host_the_daemon_looks_up_is_a_leak() {
    let result = run_with(&scenario(SMALL), None, |_| {
        assert!(alondra_foundation::outside::connect("example.invalid").is_err());
        assert!(alondra_foundation::outside::connect("127.0.0.1").is_ok(), "the daemon itself is inside the world");
    });
    match result {
        Err(ScenarioError::Leak(what)) => assert_eq!(what, "network example.invalid"),
        other => panic!("expected a leak, found {:?}", other.map(|_| ())),
    }
}

/// `TEST_TMPDIR` is the test's too, but outside the folder a scenario's world lives in.
// spec: outside-world/isolation/git-only-on-its-own-repositories
#[test]
fn git_on_a_repository_the_scenario_did_not_make_is_a_leak() {
    let outside = tempfile::tempdir_in(std::env::var_os("TEST_TMPDIR").unwrap()).unwrap();
    std::fs::create_dir(outside.path().join(".git")).unwrap();
    std::fs::write(outside.path().join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let git_status = |folder: &std::path::Path| alondra_foundation::outside::Command::new("git").arg("status").current_dir(folder).output();
    let result = run_with(&scenario(SMALL), None, |_| {
        assert_eq!(git_status(outside.path()).unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    });
    match result {
        Err(ScenarioError::Leak(what)) => assert_eq!(what, "process git status"),
        other => panic!("expected a leak, found {:?}", other.map(|_| ())),
    }

    let nowhere = test_support::Directory::for_unix_socket();
    std::fs::create_dir_all(&*nowhere).unwrap();
    run_with(&scenario(SMALL), None, |_| {
        assert_eq!(git_status(&nowhere).unwrap().status.code(), Some(128));
    })
    .expect("a folder of no repository is no leak");
}

// spec: outside-world/isolation/hosts-end-with-the-scenario
#[test]
fn the_hosts_of_a_scenario_that_ends_well_end_with_it() {
    let working = format!("{SMALL}\n[[step]]\ndo = \"node\"\ntask = \"t1\"\n\n[[step]]\ndo = \"rest\"\nmax = \"5m\"\n");
    let mut hosts = None;
    run_with(&scenario(&working), None, |probe| hosts = Some(probe.hosts.clone())).expect("the scenario ends well");
    let members = hosts.unwrap().members();
    assert!(!members.is_empty(), "the scenario starts a host");
    for member in &members {
        assert!(!alondra_process_group::alive(member).unwrap(), "{member} outlived the scenario");
    }
}

/// The run fails right after a restart, while the host the first daemon started was left running for
/// the next one to adopt.
// spec: outside-world/isolation/hosts-end-with-the-scenario
#[test]
fn the_hosts_of_a_scenario_that_fails_end_with_it() {
    let failing = format!("{SMALL}\n[[step]]\ndo = \"node\"\ntask = \"t1\"\n\n[[step]]\ndo = \"rest\"\nmax = \"5m\"\n\n[[step]]\ndo = \"restart\"\n\n[[step]]\ndo = \"checkpoint\"\nname = \"failing\"\nscreens = [\"home\"]\n\n[[step.expect]]\ncheck = \"task_state\"\ntask = \"t1\"\nstate = \"done\"\n");
    let mut hosts = None;
    let failure = run_with(&scenario(&failing), None, |probe| hosts = Some(probe.hosts.clone())).err().expect("the task is not done");
    assert!(failure.to_string().contains("failing"), "{failure}");
    let members = hosts.unwrap().members();
    assert!(!members.is_empty(), "the scenario starts a host");
    for member in &members {
        assert!(!alondra_process_group::alive(member).unwrap(), "{member} outlived the scenario");
    }
}

/// A panic skips the teardown of the run: only what the run wrote down ends the host it started.
// spec: outside-world/isolation/hosts-end-with-the-scenario
#[test]
fn the_hosts_of_a_scenario_that_panics_end_with_it() {
    let folder = test_support::Directory::for_unix_socket();
    std::fs::create_dir_all(&*folder).unwrap();
    let mut hosts = None;
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_with(&scenario(SMALL), None, |probe| {
            use std::io::{Seek, Write};
            let mut bootstrap = tempfile::tempfile().unwrap();
            bootstrap.write_all(&crate::claude_host::bootstrap_at(&folder.join("s"))).unwrap();
            bootstrap.rewind().unwrap();
            let spawn = alondra_agent_runtime::owned_host::HostSpawn {
                executable: std::path::Path::new("host"),
                artifact: std::path::Path::new("host"),
                state_dir: &folder,
                environment: &Default::default(),
                confinement: None,
                stdin: bootstrap,
            };
            probe.launcher.get().spawn(spawn).unwrap();
            hosts = Some(probe.hosts.clone());
            panic!("the scenario panics with its host running");
        })
    }));
    assert!(run.is_err(), "the run panicked");
    let members = hosts.expect("the host started").members();
    assert!(!members.is_empty(), "the host has a process");
    for member in &members {
        assert!(!alondra_process_group::alive(member).unwrap(), "{member} outlived the scenario");
    }
}
