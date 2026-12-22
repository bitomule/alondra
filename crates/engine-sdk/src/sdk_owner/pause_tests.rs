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

/// Free bytes over the line that opens the disk's incident and under the one a held node returns
/// at with nothing else at work.
const NO_ROOM: u64 = 6_000_000_000;

/// The Mac's disk as the daemon measures it, with `free` bytes free, and what follows from it for
/// the room of one more build.
fn measure_disk(slice: &Slice, free: u64) {
    measure_disk_of(&slice.domain, free);
}

fn measure_disk_of(domain: &DomainRuntime, free: u64) {
    alondra_engine_admission::measure_machine(domain, &alondra_core::Machine { memory_total: 16 << 30, memory_available: 12 << 30,
        memory_free_percent: Some(75), cpus: 11, disk_total: 500_000_000_000, disk_available: free, ..Default::default() },
        alondra_engine_ports::disk::Space { total: 500_000_000_000, free, purgeable: 0 });
    alondra_engine_admission::machine_watch::record_build_room(domain, alondra_core::now_millis());
}

/// The Mac's memory as measured at `at`, with `free` percent of it free.
fn measure_memory(slice: &Slice, free: u32, at: i64) {
    alondra_engine_admission::measure_machine(&*slice.domain, &alondra_core::Machine { at, memory_total: 16 << 30,
        memory_available: (16u64 << 30) * u64::from(free) / 100, memory_free_percent: Some(free), cpus: 11,
        disk_total: 500_000_000_000, disk_available: 100_000_000_000, ..Default::default() },
        alondra_engine_ports::disk::Space { total: 500_000_000_000, free: 100_000_000_000, purgeable: 0 });
}

fn running_reason(domain: &DomainRuntime) -> Option<alondra_domain_model::RunningReason> {
    domain.read().state().tasks[&alondra_domain_model::TaskId::from(super::fixtures::TASK)].running_reason
}

#[cfg(not(feature = "real-hosts"))]
mod held_turns {
    use super::*;
    use super::super::fixtures::TASK;
    use super::super::step_fixtures::release::{close_resting_hosts, gate_look};
    use alondra_domain_model::{DISK_ROOM_AGAIN, RunningReason};
    use alondra_engine_admission::AdmissionOf as _;
    use crate::engine_fixtures::owner::Hosts as _;

    /// A kept message, whose turn the fake Claude keeps open once it is handed.
    const MESSAGE: &str = "consume-and-hold";

    fn serve(slice: &Slice) {
        slice.domain.enable_sdk(slice.backend.clone());
        slice.domain.admission().tune(crate::admission::Tuning::UNPACED);
    }

    fn tell(slice: &Slice) {
        slice.run(&Actor::System, "kept-message", Command::TellNode {
            task_id: TASK.into(), text: MESSAGE.into(), from_user: true, answers: None });
    }

    fn pending(slice: &Slice) -> usize {
        Slice::lifecycle(&*slice.domain).pending_inputs().len()
    }

    fn handed(slice: &Slice, text: &str) -> usize {
        slice.prompts().iter().filter(|prompt| prompt.contains(text)).count()
    }

    async fn until_handed(slice: &Slice, domain: &DomainRuntime, text: &str) {
        let mut changed = domain.subscribe();
        changed.wait_for(|_| handed(slice, text) > 0).await.unwrap();
    }

    /// The task's node ended its turn and its host closed.
    async fn rested(slice: &Slice) {
        serve(slice);
        let mut driver = slice.launch();
        slice.settle(&mut driver);
        slice.domain.add_sdk_owner(Owner::spawn(driver));
        close_resting_hosts(&slice.domain, &[TASK]).await;
    }

    /// The disk held the task's next turn while its turn ran; the turn ended and its host closed.
    async fn rested_on_the_disk(slice: &Slice) {
        serve(slice);
        measure_disk(slice, NO_ROOM);
        let mut driver = slice.launch_with("run the suites");
        assert!(slice.domain.admission().hold_back(&*slice.domain, &driver.agent().0, alondra_engine_ports::admission::Reason::Disk, alondra_core::now_millis()));
        slice.settle(&mut driver);
        slice.domain.add_sdk_owner(Owner::spawn(driver));
        close_resting_hosts(&slice.domain, &[TASK]).await;
        assert_eq!(pending(slice), 0, "nothing waits to be handed");
    }

    /// One look ends the pause; the daemon looks again on that change, and gives the turn.
    async fn room_returns(slice: &Slice) {
        measure_disk(slice, 100_000_000_000);
        gate_look(slice).await;
        gate_look(slice).await;
    }

    // spec: task-flow/held-input/no-host-while-held [unit]
    // spec: task-flow/held-input/held-message-handed-on-turn [unit]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_message_for_a_task_memory_holds_starts_no_host_and_is_handed_once_on_its_turn() {
        let slice = Slice::new();
        rested(&slice).await;
        let starts = slice.starts().len();
        let before = slice.hosts.prompts().len();
        let now = alondra_core::now_millis();
        measure_memory(&slice, 3, now - 600_000);
        tell(&slice);
        slice.domain.join_retakes();
        let hosts_before_the_look = slice.domain.node_groups();
        if !hosts_before_the_look.is_empty() {
            slice.domain.stop_sdk_owners();
        }
        assert_eq!(hosts_before_the_look, Vec::<i32>::new(), "the message brought a host back before the gate looked at the memory");
        gate_look(&slice).await;
        assert_eq!(slice.starts().len(), starts, "no host starts while the gate holds the turn");
        assert_eq!(running_reason(&slice.domain), Some(RunningReason::Memory));
        assert_eq!(pending(&slice), 1);

        measure_memory(&slice, 75, alondra_core::now_millis() - 120_000);
        measure_memory(&slice, 75, alondra_core::now_millis());
        gate_look(&slice).await;
        until_handed(&slice, &slice.domain, MESSAGE).await;
        assert_eq!((slice.starts().len(), handed(&slice, MESSAGE)), (starts + 1, 1));
        let inputs = slice.hosts.prompts();
        assert!(inputs[before].contains(MESSAGE), "the message is the first input the new host gets, wakes included: {:?}", &inputs[before..]);
        let mut changed = slice.domain.subscribe();
        changed.wait_for(|_| running_reason(&slice.domain) == Some(RunningReason::Working)).await.unwrap();
        slice.domain.stop_sdk_owners();
    }

    // spec: task-flow/held-input/unhanded-input-keeps-the-host [unit]
    #[test]
    fn a_host_holding_a_message_it_has_not_handed_is_not_closed() {
        let slice = Slice::new();
        let mut driver = slice.launch();
        slice.settle(&mut driver);
        assert!(Slice::lifecycle(&*slice.domain).can_release_host(), "it rests with nothing in it");
        tell(&slice);
        assert!(!Slice::lifecycle(&*slice.domain).can_release_host(), "the message it has not handed keeps it");
        while !driver.settle_release().unwrap() {}
        assert!(!driver.releases);
        assert_eq!(pending(&slice), 1);
        driver.stop().unwrap();
    }

    // spec: task-flow/held-input/message-during-release [unit]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_message_told_while_the_host_closes_is_handed_once_by_the_next_host() {
        let slice = Slice::new();
        serve(&slice);
        let mut driver = slice.launch();
        slice.settle(&mut driver);
        while !driver.settle_release().unwrap() {}
        assert!(driver.releases, "the node rests with nothing in its host");
        slice.give_slots_back(&[TASK]);
        tell(&slice);
        slice.domain.admission().tune(crate::admission::Tuning { spacing: 0, limit: Some(crate::admission::Limit::Fixed(0)) });
        assert!(driver.release_host().is_err(), "a task that moved on does not stay without a host");
        slice.domain.gate().record_turn_holds(alondra_core::now_millis());
        assert_eq!(running_reason(&slice.domain), Some(RunningReason::Turn));
        slice.domain.admission().tune(crate::admission::Tuning::UNPACED);
        gate_look(&slice).await;
        driver.releases = false;
        driver.host_closed = true;
        let mut replacement = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
        slice.until(&mut replacement, |slice| handed(slice, MESSAGE) > 0);
        assert_eq!(handed(&slice, MESSAGE), 1);
        replacement.stop().unwrap();
    }

    // spec: disk-gate/room-wakes/resting-task-wakes-on-room [unit]
    // spec: disk-gate/room-wakes/no-room-no-host [unit]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_task_resting_on_the_disk_gets_a_host_only_when_a_reading_finds_room() {
        let slice = Slice::new();
        rested_on_the_disk(&slice).await;
        let starts = slice.starts().len();
        for _ in 0..5 {
            measure_disk(&slice, NO_ROOM);
            gate_look(&slice).await;
        }
        assert_eq!(slice.starts().len(), starts, "no host starts while the readings find no room");
        assert_eq!(running_reason(&slice.domain), Some(RunningReason::Disk));

        slice.hosts.hold();
        room_returns(&slice).await;
        until_handed(&slice, &slice.domain, DISK_ROOM_AGAIN).await;
        assert_eq!((slice.starts().len(), handed(&slice, DISK_ROOM_AGAIN)), (starts + 1, 1));
        let mut changed = slice.domain.subscribe();
        changed.wait_for(|_| running_reason(&slice.domain) == Some(RunningReason::Working)).await.unwrap();
        slice.domain.stop_sdk_owners();
    }

    // spec: disk-gate/room-wakes/pending-message-replaces-the-line [unit]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_task_resting_on_the_disk_with_a_message_pending_is_handed_that_message_and_no_extra_line() {
        let slice = Slice::new();
        rested_on_the_disk(&slice).await;
        let starts = slice.starts().len();
        tell(&slice);
        room_returns(&slice).await;
        until_handed(&slice, &slice.domain, MESSAGE).await;
        assert_eq!((slice.starts().len(), handed(&slice, MESSAGE), handed(&slice, DISK_ROOM_AGAIN)), (starts + 1, 1, 0));
        slice.domain.stop_sdk_owners();
    }

    // spec: disk-gate/room-wakes/restart-keeps-the-disk-wait [unit]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_restart_keeps_the_wait_for_the_disk() {
        let slice = Slice::new();
        rested_on_the_disk(&slice).await;
        slice.domain.stop_sdk_owners();
        let starts = slice.starts().len();
        let restarted = slice.restart();
        restarted.enable_sdk(slice.backend.clone());
        restarted.admission().tune(crate::admission::Tuning::UNPACED);
        let look = async || {
            crate::admission::pass_at(&*restarted, &slice._home, alondra_core::now_millis()).await.unwrap();
            restarted.join_retakes();
        };
        measure_disk_of(&restarted, NO_ROOM);
        look().await;
        assert_eq!((slice.starts().len(), running_reason(&restarted)), (starts, Some(RunningReason::Disk)));

        measure_disk_of(&restarted, 100_000_000_000);
        look().await;
        look().await;
        until_handed(&slice, &restarted, DISK_ROOM_AGAIN).await;
        assert_eq!(slice.starts().len(), starts + 1);
        restarted.stop_sdk_owners();
    }
}

// spec: task-flow/stall/node-says-the-disk-stopped-it [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_says_the_disk_stopped_it_waits_for_the_disk_and_the_same_node_resumes() {
    use alondra_domain_model::RunningReason;
    use alondra_engine_admission::AdmissionOf as _;
    let slice = Slice::new();
    slice.domain.enable_sdk(slice.backend.clone());
    slice.domain.admission().tune(crate::admission::Tuning::UNPACED);
    measure_disk(&slice, NO_ROOM);
    let mut driver = slice.launch_with("run the suites");
    let agent = driver.agent().0.clone();
    let now = alondra_core::now_millis();
    slice.domain.machine_watch().declare(&agent, Some(alondra_core::machine_incident::MachineResource::Disk), "the suites need room", 0, now);
    assert!(slice.domain.admission().hold_back(&*slice.domain, &agent, alondra_engine_ports::admission::Reason::Declared { reason: "the suites need room".into() }, now));
    slice.settle(&mut driver);
    super::step_fixtures::release::gate_look(&slice).await;
    let task = alondra_domain_model::TaskId::from(super::fixtures::TASK);
    let waiting = Slice::lifecycle(&*slice.domain);
    let state = slice.domain.read().state().clone();
    assert_eq!(running_reason(&slice.domain), Some(RunningReason::Disk));
    assert_eq!((waiting.empty_turns(), state.tasks[&task].stalls), (0, 0), "the turn is not counted as a stop");
    assert!(!state.interactions.values().any(alondra_domain_model::is_stall_case), "no stall case is opened");
    let generation = waiting.generation();

    measure_disk(&slice, 100_000_000_000);
    super::step_fixtures::release::gate_look(&slice).await;
    slice.until(&mut driver, |slice| slice.prompts().iter().any(|prompt| prompt.contains("have room again: carry on with your task")));
    assert_eq!(Slice::lifecycle(&*slice.domain).generation(), generation, "the same node goes on, with no new execution");
    driver.stop().unwrap();
}
