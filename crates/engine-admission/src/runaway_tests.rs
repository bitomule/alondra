use super::*;
use alondra_engine_ports::hosts::SdkHosts;
use std::sync::Arc;

const GIB: u64 = 1 << 30;
const MAC: u64 = 24 * GIB;
const WEEK: Millis = NOTING_ONLY;

fn row(pid: i32, parent: i32, group: i32, program: &str) -> Process {
    Process { pid, parent, group, argv: vec![program.to_owned()] }
}

/// A node's host (group 100) with its MCP server, a call in a group of its own (200) and its test
/// child, and a program no node started.
fn table() -> Vec<Process> {
    vec![
        row(100, 1, 100, "/usr/bin/node"),
        row(101, 100, 100, "/usr/bin/context7-mcp"),
        row(200, 100, 200, "/bin/zsh"),
        row(201, 200, 200, "/Users/ana/build/runner"),
        row(300, 1, 300, "/Applications/Browser"),
    ]
}

fn agent(name: &str) -> AgentId {
    AgentId(name.to_owned())
}

#[test]
fn the_calls_of_a_node_are_what_runs_under_its_host_outside_the_hosts_own_group() {
    let groups = BTreeMap::from([(agent("a"), 100)]);
    assert_eq!(calls(&table(), &groups), [(agent("a"), 200), (agent("a"), 201)], "never the host, its MCP server or what no node started");
    assert!(calls(&table(), &BTreeMap::new()).is_empty());
}

#[test]
fn a_process_is_asked_to_end_once_then_killed_on_a_later_sample_and_forgotten_when_it_is_back_under() {
    let guard = Guard::default();
    let over = |pid| Over { agent: agent("a"), pid, name: "runner".into(), bytes: 9 * GIB };
    assert_eq!(guard.step(0, vec![over(201)], false), [Action::Ask(over(201))]);
    assert!(guard.step(KILL_AFTER - 1, vec![over(201)], false).is_empty(), "it is given time to end");
    assert_eq!(guard.step(KILL_AFTER, vec![over(201)], false), [Action::Kill(201)]);
    assert!(guard.step(KILL_AFTER + 1, vec![], false).is_empty());
    assert_eq!(guard.step(KILL_AFTER + 2, vec![over(201)], false), [Action::Ask(over(201))], "a process that came back over is asked again");
}

#[test]
fn a_noting_guard_notes_each_process_once_and_ends_nothing() {
    let guard = Guard::default();
    let over = Over { agent: agent("a"), pid: 201, name: "runner".into(), bytes: 9 * GIB };
    assert_eq!(guard.step(0, vec![over.clone()], true), [Action::Note(over.clone())]);
    assert!(guard.step(1, vec![over], true).is_empty());
}

struct World {
    _home: crate::test_support::Directory,
    domain: crate::DomainRuntime,
    processes: Arc<alondra_engine_doubles::processes::Processes>,
}

fn world() -> World {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = crate::wiring::open(&home).unwrap();
    let hosts = Arc::new(alondra_engine_doubles::hosts::NoHosts::default());
    hosts.set_node_groups(&[("a", 100)]);
    domain.ports().provide::<dyn SdkHosts>(hosts);
    let processes = alondra_engine_doubles::processes::of(domain.ports());
    processes.set_table(table());
    World { _home: home, domain, processes }
}

// spec: memory-guard/ends-a-runaway-process/ends-a-runaway-process [unit] memory-guard/ends-a-runaway-process/ends-a-runaway-process-2 [unit]
#[test]
fn a_call_past_a_third_of_the_memory_is_ended_once_the_week_of_noting_is_over() {
    let world = world();
    world.processes.set_footprints(&[(100, 12 * GIB), (101, 12 * GIB), (200, GIB), (201, 9 * GIB), (300, 12 * GIB)]);
    watch(&world.domain, MAC, 0);
    assert!(world.processes.signals().is_empty(), "the first week it ends nothing");
    let noted = std::fs::read_to_string(world.domain.home().join(NOTED_FILE)).unwrap();
    assert!(noted.contains(",a,201,runner,"), "it notes what it would have ended: {noted}");
    assert_eq!(noted.lines().count(), 1, "once for the process, not at every sample");

    watch(&world.domain, MAC, WEEK - 1);
    assert!(world.processes.signals().is_empty());
    watch(&world.domain, MAC, WEEK);
    assert_eq!(world.processes.signals(), [(vec![201], libc::SIGTERM)], "only the call over the limit, never the host, its MCP server or another program");
    watch(&world.domain, MAC, WEEK + KILL_AFTER);
    assert_eq!(world.processes.signals().last(), Some(&(vec![201], libc::SIGKILL)));
}

// spec: memory-guard/ends-a-runaway-process/leaves-the-rest-alone [unit]
#[test]
fn a_call_under_a_third_of_the_memory_is_left_alone() {
    let world = world();
    world.processes.set_footprints(&[(100, 12 * GIB), (101, 12 * GIB), (200, 8 * GIB), (201, 8 * GIB), (300, 12 * GIB)]);
    watch(&world.domain, MAC, 0);
    watch(&world.domain, MAC, WEEK);
    watch(&world.domain, MAC, WEEK + KILL_AFTER);
    assert!(world.processes.signals().is_empty(), "exactly a third is not past it");
}

#[test]
fn the_week_of_noting_counts_from_the_first_look_and_survives_a_restart() {
    let world = world();
    world.processes.set_footprints(&[(201, 9 * GIB)]);
    watch(&world.domain, MAC, 1_000);
    let kept = std::fs::read_to_string(world.domain.home().join(SINCE_FILE)).unwrap();
    assert_eq!(kept.trim(), "1000");
    let again = Guard::default();
    assert_eq!(again.since(world.domain.home(), 5 * WEEK), 1_000, "a new daemon reads when the first one began");
}

const BOUNDARY: &str = include_str!("../../../specs/memory-guard/boundary.toml");

// spec: memory-guard/boundary/depends-on-no-component [unit]
#[test]
fn the_memory_guard_depends_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}
