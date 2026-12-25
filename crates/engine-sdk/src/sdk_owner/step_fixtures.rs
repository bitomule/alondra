// implements: session-recovery/bounded-recovery
//! What the owner's tests (`tests`) and its Codex cases (`codex_tests`) both do: settle a node's
//! case, tell it something, close the hosts that rest, and watch a test process that holds a host.
use super::*;
use super::fixtures::*;
use crate::domain_runtime::DomainRuntime;

/// The orchestrator settles the case the task rests on: its node gets `instruction`.
pub fn instruct(domain: &dyn alondra_engine_ports::Runtime, instruction: &str) {
    let (case, _) = Slice::read_cards(domain).into_iter().find(|(card, settled)| !settled && card.starts_with(STALLED_PREFIX)).expect("an open case");
    let state = domain.state();
    let settle = Command::SettleStall { case_id: case.as_str().into(), task_id: TASK.into(), outcome: StallOutcome::Instruct { text: instruction.into() } };
    let orchestrator = Actor::Orchestrator { generation: state.orchestrator_generation };
    assert!(domain.execute_with(&orchestrator, &envelope(&state, &format!("settle-{case}"), settle), None, None, || Ok(())).unwrap().changed);
}

/// Tells the node `text` as the user does from a client.
pub fn tell(slice: &Slice, driver: &Driver, text: &str) {
    let message: crate::domain_messages::MessageBody = serde_json::from_value(serde_json::json!({"text": text})).unwrap();
    tokio::runtime::Runtime::new().unwrap()
        .block_on(crate::domain_messages::deliver(&*slice.domain, &slice._home, &user(), "Alice", driver.agent(), message, true))
        .unwrap();
}

#[cfg(feature = "real-hosts")]
pub fn survivors(processes: &[alondra_process_group::Member]) -> Vec<String> {
    processes.iter().filter(|process| alondra_process_group::alive(process).unwrap()).map(ToString::to_string).collect()
}

#[cfg(feature = "real-hosts")]
/// Starts the ignored test `name` in a process of its own, with one test thread: the runner then
/// writes `test <name> ... ` before the test runs, on the line the test prints to next.
pub fn test_process_holding(name: &str) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "--nocapture", name])
        .env("RUST_TEST_THREADS", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap()
}

#[cfg(feature = "real-hosts")]
/// The `<group> <folder>` a test process announces on a line of its own once it holds its host.
/// Its output ending first fails the test with how the process ended.
pub fn host_announcement(owner: &mut std::process::Child) -> String {
    use std::io::BufRead;
    let announced = std::io::BufReader::new(owner.stdout.take().unwrap()).lines().map_while(Result::ok)
        .find_map(|line| line.strip_prefix("holding ").map(str::to_owned));
    announced.unwrap_or_else(|| panic!("the test process ended without announcing its host: {:?}", owner.wait()))
}

#[cfg(feature = "real-hosts")]
pub fn archived_receipt_after_an_empty_successor(slice: &Slice, mut driver: Driver) -> Driver {
    slice.settle(&mut driver);
    instruct(&*driver.domain, "Keep the archived receipt");
    assert!(driver.claim_record_and_offer_without_receipt());
    let (intent, input): (i64, String) = slice.observer().query_row(
        "SELECT id,input_id FROM lifecycle_dispatches WHERE task_id=?1 AND status='claimed' ORDER BY id DESC LIMIT 1",
        [TASK], |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    let stamp = lifecycle(&*driver.domain).execution().unwrap().clone();
    let generation = driver.worker.owner_generation().unwrap();
    driver.domain.own(driver.scope.clone(), |owner| owner.resolve(&stamp, intent, generation, DispatchReceipt::Uncertain)).unwrap();
    while lifecycle(&*driver.domain).pending_inputs().iter().any(|pending| pending.as_str() == input) {
        driver.observe_written().unwrap();
    }
    slice.settle(&mut driver);
    assert!(Slice::read_cards(&*driver.domain).iter().any(|(card, settled)| !settled && card.starts_with(STALLED_PREFIX)),
        "the original turn reached its case before its host is stopped");
    driver.stop().unwrap();
    drop(driver);
    let restarted = slice.restart();
    let mut successor = slice.take_over(&restarted);
    assert_eq!(slice.observer().query_row("SELECT status FROM lifecycle_dispatches WHERE id=?1", [intent], |row| row.get::<_, String>(0)).unwrap(), "uncertain");
    let mut journal = alondra_agent_protocol::FramedReader::new(std::fs::File::open(successor.worker.state_directory().join("outbox")).unwrap());
    let mut attached = 0;
    while let Some(frame) = journal.read().unwrap() {
        match frame.body {
            alondra_agent_protocol::Body::Attached(_) => attached += 1,
            alondra_agent_protocol::Body::Command(_) => panic!("the successor has not received a command"),
            _ => {}
        }
    }
    assert_eq!(attached, 1);
    successor.stop().unwrap();
    drop(successor);
    let restarted = slice.restart();
    let mut resumed = slice.take_over(&restarted);
    let observer = slice.observer();
    assert_eq!(observer.query_row("SELECT count(*) FROM provider_receipt_proofs WHERE intent_id=?1 AND outcome='handed'", [intent], |row| row.get::<_, i64>(0)).unwrap(), 1,
        "the current host cannot answer for the original, but its complete archive can");
    assert_eq!(observer.query_row("SELECT status FROM lifecycle_dispatches WHERE id=?1", [intent], |row| row.get::<_, String>(0)).unwrap(), "uncertain");
    assert_eq!(observer.query_row("SELECT status FROM lifecycle_dispatch_certainty WHERE id=?1", [intent], |row| row.get::<_, String>(0)).unwrap(), "handed");
    instruct(&*restarted, "Continue after the archived receipt");
    assert!(lifecycle(&*restarted).pending_inputs().iter().any(|input|
        observer.query_row("SELECT body FROM lifecycle_inputs WHERE task_id=?1 AND input_id=?2", rusqlite::params![TASK, input.as_str()], |row| row.get::<_, String>(0)).unwrap() == "Continue after the archived receipt"),
        "the later message waits for actual provider consumption");
    resumed.step(&|| false).unwrap();
    resumed
}

/// The release of the hosts that rest (`crate::idle_release`), as the daemon's looks run it.
pub mod release {
    use super::*;
    use alondra_engine_admission::AdmissionOf as _;
    use crate::idle_release::{Rests, Timing, pass};

    pub const WAIT: Timing = Timing { wait: 1_000 };

    pub fn enable(slice: &Slice) {
        slice.domain.enable_sdk(slice.backend.clone());
        slice.domain.admission().ignore_mac();
        slice.domain.admission().tune(crate::admission::Tuning { spacing: 0, limit: Some(crate::admission::Limit::Fixed(6)) });
    }

    /// Two looks a wait apart: the second finds every resting host due.
    pub fn look_after_the_wait(domain: &DomainRuntime) {
        let mut rests = Rests::default();
        let now = alondra_core::now_millis();
        pass(domain, &mut rests, now, now, &WAIT);
        pass(domain, &mut rests, now + WAIT.wait, now + WAIT.wait, &WAIT);
    }

    /// The daemon's looks until every task's host closed. An owner that finds its node still settling
    /// when it is asked refuses and forgets the request, so a look that asked once is not enough: the
    /// daemon asks again at its next look, and so does this.
    pub async fn close_resting_hosts(domain: &DomainRuntime, tasks: &[&str]) {
        let released = || tasks.iter().all(|task| domain.read().state().lifecycle_of(&TaskId::from(*task)).is_ok_and(|lifecycle| lifecycle.host_released()));
        while !released() {
            look_after_the_wait(domain);
            tokio::task::yield_now().await;
        }
        until_released(domain, tasks).await;
    }

    pub async fn until_released(domain: &DomainRuntime, tasks: &[&str]) {
        let mut changed = domain.subscribe();
        let released = |domain: &DomainRuntime| {
            let read = domain.read();
            tasks.iter().all(|task| read.state().lifecycle_of(&TaskId::from(*task)).is_ok_and(|lifecycle| lifecycle.host_released()))
        };
        let arrived = changed.wait_for(|_| released(domain));
        arrived.await.unwrap();
        let ended = async { while !domain.node_groups().is_empty() { tokio::task::yield_now().await } };
        ended.await;
        // The release is recorded before the owner reads as ended, and its thread drops its driver
        // and records its end after that. The wait is for the thread of every owner of these tasks to
        // finish, whether or not it reads as ended yet, so nothing of the old owner runs after it.
        let settling = || domain.sdk_owners().held.lock_or_recover("the SDK owners").iter()
            .any(|owner| tasks.contains(&owner.task.0.as_str()) && owner.thread.as_ref().is_some_and(|thread| !thread.is_finished()));
        let finished = async { while settling() { tokio::task::yield_now().await } };
        finished.await;
    }

    /// The gate's look, which gives the turns that wait a slot and takes over the tasks with no host.
    pub async fn gate_look(slice: &Slice) {
        crate::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
        slice.domain.join_retakes();
    }

    /// Tells `task` something, and takes the gate's look that lets its turn go on.
    pub async fn tell(slice: &Slice, task: &str, text: &str) {
        crate::domain_messages::tell_sdk_node(&*slice.domain, &task.into(), crate::node_push::ALONDRA, text, &format!("tell-{task}-{text}"), false).unwrap();
        gate_look(slice).await;
    }
}

/// A daemon that starts again finds the host of `driver` lost however often it ends it: each takeover
/// fails with `why`, and after six in a row the task cannot start.
#[cfg(not(feature = "real-hosts"))]
pub fn haunted_host_ends_in_cannot_start(slice: &Slice, driver: Driver, why: &str) {
    alondra_core::clock::VirtualRuntime::new(1_766_620_800_000).unwrap().block_on(async {
        let log = alondra_foundation::log::record_run();
        let group = driver.worker.host_group().unwrap();
        let folder = driver.worker.state_directory().to_owned();
        drop(driver);
        slice.hosts.hosts.haunt(&folder, true);
        let restarted = slice.restart();
        restarted.enable_sdk(slice.backend.clone());
        adopt_all(&(restarted.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &slice.backend);
        restarted.join_retakes();
        let case = cannot_start(&restarted).unwrap_or_else(|| panic!("the takeovers go on: {:?}", log.lines()));
        assert!(case.contains(why), "{case}");
        assert!(restarted.state().unwrap().open_user_card(&TASK.into()).is_none());
        let failed: Vec<String> = log.lines().into_iter().filter(|line| line.contains("no host took")).collect();
        assert_eq!(failed.len(), 6, "{failed:?}");
        for (line, number) in failed.iter().zip(1..) {
            assert!(line.contains(&format!("failure {number} in a row")) && line.contains(why), "{line}");
        }
        slice.hosts.hosts.haunt(&folder, false);
        slice.hosts.kill(group);
        restarted.stop_sdk_owners();
    });
}
