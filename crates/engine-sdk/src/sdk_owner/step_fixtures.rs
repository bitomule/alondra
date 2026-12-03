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

    /// How long a release test waits for a state of the daemon before it fails with what the daemon
    /// holds: far past what a whole run of the target takes on a loaded Mac, and short of the target's
    /// own limit, so only a state that never comes reaches it, and it fails with its cause instead of
    /// ending as a timeout that says nothing.
    pub const STUCK_AFTER: std::time::Duration = std::time::Duration::from_secs(180);

    /// When a wait of a release test stops waiting and fails.
    #[derive(Clone, Copy)]
    pub struct Deadline(std::time::Instant);

    impl Deadline {
        pub fn after(limit: std::time::Duration) -> Self {
            Self(std::time::Instant::now() + limit)
        }

        pub fn passed(&self) -> bool {
            std::time::Instant::now() >= self.0
        }

        fn left(&self) -> std::time::Duration {
            self.0.saturating_duration_since(std::time::Instant::now())
        }

        /// Fails with what the daemon holds of `tasks` once the deadline passed.
        pub fn check(&self, domain: &DomainRuntime, tasks: &[&str], waiting_for: &str) {
            if self.passed() {
                stuck(domain, tasks, waiting_for);
            }
        }
    }

    /// Fails the test with what the daemon holds of `tasks` while it waited for `waiting_for`: each
    /// task's lifecycle journal, where it stands and its slot at the gate, the open cards, and the
    /// owners and takeovers of the daemon's hosts.
    pub fn stuck(domain: &DomainRuntime, tasks: &[&str], waiting_for: &str) -> ! {
        let state = domain.state().unwrap();
        let mut report = format!("the daemon never got to {waiting_for}");
        for task in tasks {
            let id = TaskId::from(*task);
            let journal: Vec<String> = state.lifecycle_journal.get(&id).into_iter().flatten()
                .map(|record| serde_json::to_value(record).unwrap()["kind"].as_str().unwrap_or_default().to_owned()).collect();
            let standing = state.lifecycle_of(&id).map(|lifecycle| format!("host released {}, activity {:?}, {} pending input(s)",
                lifecycle.host_released(), lifecycle.activity(), lifecycle.pending_inputs().len()));
            report += &format!("\n{task}: {standing:?}; waits for a slot {}, holds one {}; journal {journal:?}",
                domain.gate().waits_for_slot(&state, &id), domain.admission().gave_slot(&id));
        }
        let cards: Vec<&str> = state.interactions.values()
            .filter(|card| !card.withdrawn && matches!(&card.payload, InteractionPayload::Question { answer: None, .. }))
            .map(|card| card.id.0.as_str()).collect();
        report += &format!("\nopen cards {cards:?}");
        let owners = domain.sdk_owners().held.lock_or_recover("the SDK owners");
        let ended = owners.iter().filter(|owner| owner.ended()).count();
        let finished = owners.iter().filter(|owner| owner.thread.as_ref().is_none_or(std::thread::JoinHandle::is_finished)).count();
        report += &format!("\nowners held {}, ended {ended}, threads finished {finished}; a takeover under way {}; host groups {:?}",
            owners.len(), domain.retaking(), domain.node_groups());
        drop(owners);
        panic!("{report}");
    }

    /// The daemon's looks until every task's host closed. An owner that finds its node still settling
    /// when it is asked refuses and forgets the request, so a look that asked once is not enough: the
    /// daemon asks again at its next look, and so does this.
    pub async fn close_resting_hosts(domain: &DomainRuntime, tasks: &[&str]) {
        close_resting_hosts_by(domain, tasks, Deadline::after(STUCK_AFTER)).await;
    }

    pub async fn close_resting_hosts_by(domain: &DomainRuntime, tasks: &[&str], deadline: Deadline) {
        let released = || tasks.iter().all(|task| domain.read().state().lifecycle_of(&TaskId::from(*task)).is_ok_and(|lifecycle| lifecycle.host_released()));
        while !released() {
            deadline.check(domain, tasks, "the release of every task's resting host");
            look_after_the_wait(domain);
            tokio::task::yield_now().await;
        }
        until_released_by(domain, tasks, deadline).await;
    }

    pub async fn until_released(domain: &DomainRuntime, tasks: &[&str]) {
        until_released_by(domain, tasks, Deadline::after(STUCK_AFTER)).await;
    }

    pub async fn until_released_by(domain: &DomainRuntime, tasks: &[&str], deadline: Deadline) {
        let mut changed = domain.subscribe();
        let released = |domain: &DomainRuntime| {
            let read = domain.read();
            tasks.iter().all(|task| read.state().lifecycle_of(&TaskId::from(*task)).is_ok_and(|lifecycle| lifecycle.host_released()))
        };
        let arrived = changed.wait_for(|_| released(domain));
        match tokio::time::timeout(deadline.left(), arrived).await {
            Ok(arrived) => drop(arrived.unwrap()),
            Err(_) => stuck(domain, tasks, "the release of every task's host"),
        }
        while !domain.node_groups().is_empty() {
            deadline.check(domain, tasks, "the end of every host's process group");
            tokio::task::yield_now().await;
        }
        // An owner reads as ended, and lets go of its task's execution, before its thread drops its
        // driver. That drop withdraws the slot the gate gave the task (`owner_ended`): a look of the
        // gate that came before it has its slot withdrawn, and nothing looks again to give it back. So
        // the wait is for the thread to finish, which is after the drop.
        let settling = || domain.sdk_owners().held.lock_or_recover("the SDK owners").iter()
            .any(|owner| owner.ended.load(std::sync::atomic::Ordering::SeqCst) && owner.thread.as_ref().is_some_and(|thread| !thread.is_finished()));
        while settling() {
            deadline.check(domain, tasks, "the end of every ended owner's thread");
            tokio::task::yield_now().await;
        }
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
