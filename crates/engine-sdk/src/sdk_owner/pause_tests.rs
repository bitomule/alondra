use crate::domain_runtime::DomainRuntime;
use super::*;
use super::fixtures::{Slice, envelope};

fn move_node(domain: &DomainRuntime, agent: &AgentId, command: &str, event: NodeEvent) {
    let state = domain.read();
    domain.execute_fixture(&Actor::System, envelope(state.state(), command, Command::MoveNode {
        agent_id: agent.clone(), event,
    })).unwrap();
}

fn pause(since: i64) -> NodeEvent {
    NodeEvent::Paused { pause: Pause {
        reason: PauseReason::Memory, since, cut: None, turn_since: None,
        cleanup: PauseCleanup::Done, released: false,
    } }
}

fn check_pause(driver: &Driver, expected: bool, resolutions: u64) {
    let queries = measure::pause_queries();
    let tasks = measure::tasks_read();
    assert_eq!(driver.paused(), expected);
    assert_eq!(measure::pause_queries() - queries, resolutions, "only a new publication resolves the pause");
    assert_eq!(measure::tasks_read() - tasks, resolutions, "the fixture has one task belonging to this driver");
    let queries = measure::pause_queries();
    let tasks = measure::tasks_read();
    for _ in 0..32 { assert_eq!(driver.paused(), expected); }
    assert_eq!(measure::pause_queries() - queries, 0, "unchanged checks never query the domain");
    assert_eq!(measure::tasks_read() - tasks, 0, "unchanged checks never inspect tasks");
}

#[test]
fn published_pause_and_resume_are_resolved_once_by_the_driver() {
    let slice = Slice::new();
    let mut driver = slice.launch_with("consume-and-hold");
    slice.until_working(&mut driver);
    assert!(!driver.paused());
    check_pause(&driver, false, 0);
    slice.domain.wake_subscribers();
    check_pause(&driver, false, 0);
    move_node(&slice.domain, driver.agent(), "pause", pause(1));
    check_pause(&driver, true, 1);
    move_node(&slice.domain, driver.agent(), "resume", NodeEvent::Resumed);
    check_pause(&driver, false, 1);
    move_node(&slice.domain, driver.agent(), "pause-again", pause(2));
    check_pause(&driver, true, 1);
    driver.stop().unwrap();
}

#[test]
fn privacy_recovery_never_adds_input_to_a_paused_task() {
    let slice = Slice::new();
    super::step_fixtures::release::enable(&slice);
    let mut driver = slice.launch_with("consume-and-hold");
    slice.until_working(&mut driver);
    let task = TaskId::from(super::fixtures::TASK);
    let agent = driver.agent().clone();
    assert!(block_recovery_allowed(slice.domain.read().state(), &task, &agent));
    assert!(!block_recovery_allowed(slice.domain.read().state(), &task, &AgentId::from("other-node")));
    move_node(&slice.domain, &agent, "pause-privacy-recovery", pause(1));
    let before = slice.domain.read().state().revision;
    assert!(!recover_blocked(&*slice.domain, task.clone(), agent.clone(),
        alondra_process_group::Member { pid: 123, started: (1, 0), zombie: false }, "A sampled filesystem call stopped"));
    assert_eq!(slice.domain.read().state().revision, before);
    assert!(!block_recovery_allowed(slice.domain.read().state(), &task, &agent));
    move_node(&slice.domain, &agent, "resume-privacy-recovery", NodeEvent::Resumed);
    assert!(block_recovery_allowed(slice.domain.read().state(), &task, &agent));
    driver.stop().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn privacy_recovery_replaces_only_the_sampled_host_and_delivers_its_reason() {
    use super::fixtures::{Hosts as _, TASK};
    let slice = Slice::new();
    super::step_fixtures::release::enable(&slice);
    let driver = slice.launch_working();
    let agent = driver.agent().clone();
    let host = driver.worker.stopper().unwrap();
    let sampled = host.process().unwrap().unwrap();
    let session = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    slice.domain.add_sdk_owner(Owner::spawn(driver));

    let stale = alondra_process_group::Member { started: (sampled.started.0 + 1, sampled.started.1), ..sampled };
    assert!(recover_blocked(&*slice.domain, TASK.into(), agent.clone(), stale, "Must not be delivered"));
    slice.domain.join_retakes();
    assert_eq!(host.process().unwrap(), Some(sampled), "a reused PID never authorizes a stop");
    assert_eq!(slice.starts().len(), 1);

    const REASON: &str = "The sampled CLI stopped in a filesystem call. Continue with an unprotected path.";
    assert!(recover_blocked(&*slice.domain, TASK.into(), agent.clone(), sampled, REASON));
    slice.domain.join_retakes();
    super::tests::until_last_prompt_ends_with(&slice.domain, &slice.hosts, REASON).await;
    assert!(host.process().unwrap().is_none(), "the sampled host ended before its reason was delivered");
    assert_eq!(slice.starts().last().unwrap()["resume"].as_str(), Some(session.as_str()));
    assert!(slice.prompts().iter().all(|prompt| !prompt.contains("Must not be delivered")));
    assert_eq!(slice.prompts().iter().filter(|prompt| prompt.ends_with(REASON)).count(), 1);

    let replaced = slice.starts().len();
    recover_blocked(&*slice.domain, TASK.into(), agent, sampled, "Old sample");
    slice.domain.join_retakes();
    assert_eq!(slice.starts().len(), replaced, "the former host's sample cannot stop its replacement");
    slice.domain.stop_sdk_owners();
}

#[test]
fn privacy_recovery_respects_a_user_pause_after_the_sampled_host_stops() {
    use super::fixtures::TASK;
    let slice = Slice::new();
    super::step_fixtures::release::enable(&slice);
    let driver = slice.launch_working();
    let agent = driver.agent().clone();
    let host = driver.worker.stopper().unwrap();
    let sampled = host.process().unwrap().unwrap();
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    let paused = agent.clone();
    assert!(recover_blocked_after(&*slice.domain, TASK.into(), agent.clone(), sampled, "Must stay pending", move |runtime| {
        runtime.gate().pause_by_user(&paused.0, 100).unwrap();
    }));
    slice.domain.join_retakes();
    assert!(host.process().unwrap().is_none());
    assert!(slice.domain.gate().paused_by_user(&agent.0));
    assert_eq!(slice.starts().len(), 1, "the pause keeps its execution without a replacement host");
    assert!(slice.prompts().iter().all(|prompt| !prompt.contains("Must stay pending")));
    slice.domain.stop_sdk_owners();
}

#[test]
fn rebinding_a_driver_replaces_its_pause_subscription() {
    let slice = Slice::new();
    let mut driver = slice.launch_with("consume-and-hold");
    slice.until_working(&mut driver);
    assert!(!driver.paused());
    let restarted = slice.restart();
    move_node(&restarted, driver.agent(), "pause-on-new-runtime", pause(1));
    check_pause(&driver, false, 0);
    let queries = measure::pause_queries();
    let tasks = measure::tasks_read();
    driver.rebind(restarted.clone());
    assert_eq!(measure::pause_queries() - queries, 1, "rebind resolves the replacement subscription once");
    assert_eq!(measure::tasks_read() - tasks, 1);
    check_pause(&driver, true, 0);
    move_node(&restarted, driver.agent(), "resume-on-new-runtime", NodeEvent::Resumed);
    check_pause(&driver, false, 1);
    driver.stop().unwrap();
}

#[test]
fn rebinding_at_the_same_revision_observes_the_new_runtimes_publications() {
    let slice = Slice::new();
    let mut driver = slice.launch_with("consume-and-hold");
    slice.until_working(&mut driver);
    assert!(!driver.paused());
    let restarted = slice.restart();
    assert_eq!(slice.domain.read().state().revision, restarted.read().state().revision);
    let queries = measure::pause_queries();
    let tasks = measure::tasks_read();
    driver.rebind(restarted.clone());
    assert_eq!(measure::pause_queries() - queries, 1, "equal revisions still require a new subscription");
    assert_eq!(measure::tasks_read() - tasks, 1);
    check_pause(&driver, false, 0);
    move_node(&restarted, driver.agent(), "pause-after-equal-revision-rebind", pause(1));
    assert!(slice.domain.read().node_pause(driver.agent()).is_none());
    check_pause(&driver, true, 1);
    move_node(&restarted, driver.agent(), "resume-after-equal-revision-rebind", NodeEvent::Resumed);
    check_pause(&driver, false, 1);
    driver.stop().unwrap();
}

#[test]
fn a_driver_created_for_an_already_paused_host_observes_its_first_resume() {
    let slice = Slice::new();
    let mut driver = slice.launch_with("consume-and-hold");
    slice.until_working(&mut driver);
    move_node(&slice.domain, driver.agent(), "pause-before-adoption", pause(1));
    drop(driver);
    let restarted = slice.restart();
    let mut adopted = slice.take_over(&restarted);
    assert!(adopted.paused(), "adopting an existing host does not release its pause");
    check_pause(&adopted, true, 0);
    move_node(&restarted, adopted.agent(), "resume-after-adoption", NodeEvent::Resumed);
    check_pause(&adopted, false, 1);
    adopted.stop().unwrap();
}

#[test]
fn a_driver_observes_pause_publications_from_another_thread() {
    let slice = Slice::new();
    let mut driver = slice.launch_with("consume-and-hold");
    slice.until_working(&mut driver);
    assert!(!driver.paused());
    let domain = Arc::clone(&slice.domain);
    let agent = driver.agent().clone();
    std::thread::scope(|scope| {
        let (published, committed) = std::sync::mpsc::channel();
        let (proceed, next) = std::sync::mpsc::channel();
        scope.spawn(move || {
            move_node(&domain, &agent, "pause-from-writer", pause(1));
            published.send(()).unwrap();
            next.recv().unwrap();
            move_node(&domain, &agent, "resume-from-writer", NodeEvent::Resumed);
            published.send(()).unwrap();
        });
        committed.recv().unwrap();
        check_pause(&driver, true, 1);
        proceed.send(()).unwrap();
        committed.recv().unwrap();
        check_pause(&driver, false, 1);
    });
    driver.stop().unwrap();
}

#[test]
fn idle_driver_steps_reach_the_event_wait_without_querying_pause_again() {
    let slice = Slice::new();
    let mut driver = slice.launch();
    slice.settle(&mut driver);
    // The fake sends completion after the result that makes settle return.
    let completed = driver.worker.poll().unwrap().unwrap();
    let message = alondra_provider_claude::sdk_message(&completed).unwrap();
    assert_eq!(message["type"], "command_lifecycle");
    assert_eq!(message["state"], "completed");
    driver.observe_written().unwrap();
    assert!(!driver.paused());
    assert_eq!(driver.pending_permits(), 0);
    assert!(!driver.waits_for_host());
    let revision = slice.domain.read().state().revision;
    let waits = std::cell::Cell::new(0);
    let stopped = || { waits.set(waits.get() + 1); true };
    let queries = measure::pause_queries();
    let tasks = measure::tasks_read();
    for _ in 0..32 { driver.step(&stopped).unwrap(); }
    assert_eq!(measure::pause_queries() - queries, 0, "the real idle owner path does not resolve an unchanged pause");
    assert_eq!(measure::tasks_read() - tasks, 0, "idle owner steps do not inspect tasks for pause");
    assert_eq!(waits.get(), 32, "every step reached the seals wait, with no timeout needed");
    assert_eq!(slice.domain.read().state().revision, revision, "the fixture stayed idle throughout the measurement");
    driver.stop().unwrap();
}

/// The Mac's disk as the daemon measures it, with `free` bytes free, and what follows from it for
/// the room of one more build.
fn measure_disk(slice: &Slice, free: u64) {
    alondra_engine_admission::measure_machine(&*slice.domain, &alondra_core::Machine { memory_total: 16 << 30, memory_available: 12 << 30,
        memory_free_percent: Some(75), cpus: 11, disk_total: 500_000_000_000, disk_available: free, ..Default::default() },
        alondra_engine_ports::disk::Space { total: 500_000_000_000, free, purgeable: 0 });
    alondra_engine_admission::machine_watch::record_build_room(&*slice.domain, alondra_core::now_millis());
}

// spec: task-flow.stall/no-room-on-disk-pauses
// spec: task-flow.stall/room-on-disk-resumes
#[test]
fn a_turn_that_ends_without_room_for_a_build_pauses_the_node_and_the_same_node_resumes_once_there_is_room() {
    let slice = Slice::new();
    measure_disk(&slice, 8_000_000_000);
    assert!(slice.domain.read().state().disk_short, "8 GB free is under the line plus one build");
    let mut driver = slice.launch_with("run the suites");
    slice.until(&mut driver, |slice| Slice::lifecycle(&*slice.domain).awaits() == Some(&alondra_domain::Await::Machine));
    let paused = Slice::lifecycle(&*slice.domain);
    let state = slice.domain.read().state().clone();
    assert!(paused.pending_inputs().is_empty(), "no wake reaches the node");
    assert_eq!((paused.empty_turns(), state.tasks[&alondra_domain_model::TaskId::from(super::fixtures::TASK)].stalls), (0, 0), "the turn is not counted as a stop");
    assert!(!state.interactions.values().any(alondra_domain_model::is_stall_case), "no stall case is opened");
    let generation = paused.generation();

    measure_disk(&slice, 100_000_000_000);
    slice.until(&mut driver, |slice| slice.prompts().iter().any(|prompt| prompt.contains(alondra_domain_model::DISK_ROOM_AGAIN)));
    assert_eq!(Slice::lifecycle(&*slice.domain).generation(), generation, "the same node goes on, with no new execution");
    assert!(!slice.domain.read().state().disk_short);
    driver.stop().unwrap();
}
