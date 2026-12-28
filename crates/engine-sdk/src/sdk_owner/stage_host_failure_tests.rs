// implements: session-recovery
// implements: task-close/session-change
//! A change of role whose new execution was admitted keeps going when its host fails to start: the
//! next look takes the host over again instead of aborting the change and leaving the execution
//! without a host.
use crate::domain_runtime::DomainRuntime;
use crate::domain_store::provider_transition::Phase;
use crate::provider_transition::TransitionsOf as _;
use alondra_engine_admission::AdmissionOf as _;
use alondra_core::model_selection::{ModelKey, ModelProfile, TaskSelection};
use super::*;

fn runtime(domain: &Arc<DomainRuntime>) -> Arc<dyn alondra_engine_ports::Runtime> {
    domain.clone()
}

fn gate(domain: &DomainRuntime, slots: u32) {
    domain.admission().tune(crate::admission::Tuning { spacing: 0, limit: Some(crate::admission::Limit::Fixed(slots)) });
}

fn stage_steps(slice: &Slice) -> Vec<String> {
    let observer = rusqlite::Connection::open(&slice.database).unwrap();
    let mut statement = observer.prepare("SELECT phase FROM provider_transition_steps WHERE task_id=?1 ORDER BY sequence").unwrap();
    statement.query_map([TASK], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

fn admissions(domain: &DomainRuntime) -> usize {
    domain.state().unwrap().lifecycle_journal[&TaskId::from(TASK)].iter().filter(|record| matches!(record, LifecycleRecord::Admitted { .. })).count()
}

/// An approved author whose change of role started and whose turn rested, on Claude's fixture model.
async fn author_resting(slice: &Slice) {
    let mut accounts = alondra_core::accounts::AccountsConfig::fresh();
    accounts.connect(Provider::Claude);
    std::fs::write(alondra_core::options::path_in(&slice._home), accounts.to_toml()).unwrap();
    claude_ready(slice);
    slice.domain.enable_sdk(slice.backend.clone());
    slice.domain.admission().ignore_mac();
    gate(&slice.domain, 6);
    let mut chosen = TaskSelection::automatic(ModelProfile::General);
    chosen.request_model(Some(ModelKey { provider: Provider::Claude, model: "claude-fixture".into() }));
    chosen.account = Some(AccountKey::native(Provider::Claude));
    slice.run(&system(), "stages", Command::RecordTaskStages {
        task_id: TASK.into(), staged: true, reason: "It changes the release flow".into(), selections: TaskStages::role_selections(&chosen),
    });
    let (driver, card) = slice.asked("decide:plan");
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    assert!(crate::provider_transition::request_stage(&runtime(&slice.domain), &TASK.into()).unwrap());
    let mut changed = slice.domain.subscribe();
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    let rests = || {
        let lifecycle = Slice::lifecycle(&*slice.domain);
        lifecycle.turn().is_none() && lifecycle.cards().is_empty()
    };
    let waiting = async { while !rests() { changed.changed().await.unwrap() } };
    tokio::time::timeout(std::time::Duration::from_secs(60), waiting).await.expect("the author's rest");
}

/// Looks at the change of role until it stops at `stop`.
async fn stopped_at(slice: &Slice, stop: Phase) {
    let mut changed = slice.domain.subscribe();
    let stopped = async {
        loop {
            match crate::provider_transition::advance(&runtime(&slice.domain), &TASK.into()).await {
                Ok(phase) if phase == stop => return,
                Ok(Phase::Draining) => changed.changed().await.unwrap(),
                other => panic!("the change of role did not stop at {stop:?}: {other:?} after {:?}", stage_steps(slice)),
            }
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), stopped).await.expect("the change of role reaches its stop");
}

// 15 December: an implementer's host could not launch for lack of room for its bootstrap once the
// change of role had admitted its execution. The change was aborted with the execution admitted and
// no host, and the task stayed not started with nothing to start it.
#[tokio::test]
async fn an_implementer_whose_host_cannot_launch_is_taken_over_once_room_returns() {
    let slice = Slice::new();
    let task = TaskId::from(TASK);
    author_resting(&slice).await;
    gate(&slice.domain, 0);
    stopped_at(&slice, Phase::ContextReady).await;
    slice.hosts.hosts.block_next_launches(2);
    gate(&slice.domain, 6);
    let home = slice.domain.home().to_path_buf();
    for _ in 0..2 {
        crate::admission::pass(&*slice.domain, &home).await.unwrap();
        crate::provider_transition::pass(&runtime(&slice.domain)).await;
    }
    slice.domain.join_retakes();
    assert_eq!(slice.hosts.hosts.blocked_launches(), 2, "the change's start and one takeover found no room");
    assert_eq!(admissions(&slice.domain), 2, "the implementer's execution was admitted: {:?}", stage_steps(&slice));
    assert_ne!(stage_steps(&slice).last().map(String::as_str), Some("aborted"), "{:?}", stage_steps(&slice));
    let mut changed = slice.domain.subscribe();
    let handed = async {
        while !stage_steps(&slice).iter().any(|step| step == "done") {
            let _ = crate::provider_transition::advance(&runtime(&slice.domain), &task).await;
            let _ = tokio::time::timeout(std::time::Duration::from_millis(200), changed.changed()).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), handed).await.unwrap_or_else(|_| panic!("the change of role never ended: {:?}", stage_steps(&slice)));
    let state = slice.domain.state().unwrap();
    let agent = state.tasks[&task].agent_id.clone().unwrap();
    assert!(slice.domain.owns_sdk_host(&agent), "the implementer's host runs");
    slice.domain.stop_sdk_owners();
}

// 23 December: a change of session whose new execution was admitted could not start its host. Each
// failed takeover recorded its failure, which wakes the next look at the changes, and a look that
// found the takeover finished asked for a host again at once: under the scenarios' clock the
// daemon launched hosts back to back, with no pause, for as long as the launch failed. A failed
// launch is tried again at once, but only until the task counts as one that cannot start.
#[tokio::test]
async fn an_admitted_change_whose_host_cannot_launch_stops_asking_once_the_task_cannot_start() {
    let slice = Slice::new();
    author_resting(&slice).await;
    gate(&slice.domain, 0);
    stopped_at(&slice, Phase::ContextReady).await;
    slice.hosts.hosts.block_launches(true);
    gate(&slice.domain, 6);
    let home = slice.domain.home().to_path_buf();
    crate::admission::pass(&*slice.domain, &home).await.unwrap();
    for _ in 0..4 {
        crate::provider_transition::pass(&runtime(&slice.domain)).await;
        let taking = std::mem::take(&mut *slice.domain.sdk_owners().retakes.lock().unwrap());
        for (_, retake) in taking {
            retake.join().expect("the takeover ends");
        }
    }
    assert_eq!(admissions(&slice.domain), 2, "the implementer's execution was admitted: {:?}", stage_steps(&slice));
    assert_eq!(slice.hosts.hosts.blocked_launches(), 4, "the change's start and three hosts in a row, and the looks from then on try none");
    assert!(slice.domain.state().unwrap().cannot_start(&TASK.into()), "the orchestrator has its case");
    assert!(slice.domain.store.lock().unwrap().provider_transition(&TASK.into()).unwrap().is_none(), "the change that could not start its host ended");
    slice.domain.stop_sdk_owners();
}

fn handed_inputs(slice: &Slice) -> i64 {
    slice.observer().query_row("SELECT count(*) FROM lifecycle_dispatches WHERE task_id=?1 AND generation=2 AND status='handed'", [TASK], |row| row.get(0)).unwrap()
}

/// The id the implementer's first input was sent again under, once it was.
fn resent(slice: &Slice) -> Option<String> {
    slice.domain.state().unwrap().lifecycle_journal[&TaskId::from(TASK)].iter().rev().find_map(|record| match record {
        LifecycleRecord::DoubtResent { resent, .. } => Some(resent.clone()),
        _ => None,
    })
}

async fn until(slice: &Slice, what: &str, done: impl Fn() -> bool) {
    let mut changed = slice.domain.subscribe();
    let reached = async {
        while !done() {
            let _ = tokio::time::timeout(std::time::Duration::from_millis(50), changed.changed()).await;
        }
    };
    if tokio::time::timeout(std::time::Duration::from_secs(60), reached).await.is_err() {
        panic!("{what} never happened: {:?}", stage_steps(slice));
    }
}

/// The implementer's host was handed its first input and died before Claude took it up, so the
/// input went again under another id.
async fn implementer_whose_first_input_went_again(slice: &Slice) {
    author_resting(slice).await;
    gate(&slice.domain, 0);
    stopped_at(slice, Phase::ContextReady).await;
    slice.hosts.hold_prompts(&slice.backend.native);
    gate(&slice.domain, 6);
    let home = slice.domain.home().to_path_buf();
    for _ in 0..2 {
        crate::admission::pass(&*slice.domain, &home).await.unwrap();
        crate::provider_transition::pass(&runtime(&slice.domain)).await;
    }
    until(slice, "the handoff of the implementer's first input", || handed_inputs(slice) == 1).await;
    let implementer = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].agent_id.clone().unwrap();
    let session = slice.starts().last().expect("the implementer's Claude started")["session"].as_str().unwrap().to_owned();
    slice.hosts.ran_elsewhere(&session, &["Carry on"]);
    let group = slice.domain.node_groups_by_agent().into_iter().find(|(agent, _)| *agent == implementer).expect("the implementer's host runs").1;
    slice.hosts.kill(group);
    until(slice, "the resend of the implementer's first input", || resent(slice).is_some()).await;
}

// 22 December: the host of a validator died with its first input handed, so the input went again
// under another id. The change of role waited for the first id for good: the validator ran its turn,
// and its task then kept a slot for a night with no host, as the change still held its execution.
#[tokio::test]
async fn a_change_of_role_ends_when_the_new_agent_takes_up_its_first_input_sent_again() {
    let slice = Slice::new();
    let task = TaskId::from(TASK);
    implementer_whose_first_input_went_again(&slice).await;
    slice.hosts.release_prompts(&slice.backend.native);
    until(&slice, "the handoff of the input sent again", || handed_inputs(&slice) == 2).await;
    let group = slice.domain.node_groups_by_agent().into_iter().next().expect("the implementer's host runs").1;
    slice.hosts.kill(group);
    until(&slice, "the implementer's turn", || slice.domain.state().unwrap().took_up(&task, &resent(&slice).unwrap())).await;
    assert_eq!(stage_steps(&slice).last().map(String::as_str), Some("done"), "{:?}", stage_steps(&slice));
    assert!(slice.domain.state().unwrap().tasks[&task].pending_selection.is_none(), "nothing holds the task's next change");
    slice.domain.stop_sdk_owners();
}

// The task a release before left that way has no host to observe: the next look ends its change.
#[tokio::test]
async fn a_look_ends_a_change_of_role_whose_new_agent_took_its_input_up_and_has_no_host() {
    let slice = Slice::new();
    let task = TaskId::from(TASK);
    implementer_whose_first_input_went_again(&slice).await;
    slice.domain.stop_sdk_owners();
    let generation = Slice::lifecycle(&*slice.domain).execution().unwrap().generation();
    slice.run(&system(), "took-up", Command::RecordRuntimeFacts {
        task_id: task.clone(), generation, facts: vec![RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-1".into(), input: resent(&slice).unwrap() }],
    });
    assert_ne!(stage_steps(&slice).last().map(String::as_str), Some("done"), "nothing observed the change: {:?}", stage_steps(&slice));
    assert_eq!(crate::provider_transition::advance(&runtime(&slice.domain), &task).await.unwrap(), Phase::Done);
    assert_eq!(stage_steps(&slice).last().map(String::as_str), Some("done"), "{:?}", stage_steps(&slice));
    assert!(slice.domain.state().unwrap().tasks[&task].pending_selection.is_none(), "nothing holds the task's next change");
}

const WAITING: [&str; 2] = ["Also refund gift cards", "Keep the receipt number"];

/// The change to the implementer started a host that closed before it took its first input, with
/// the two messages of `WAITING` waiting for the implementer.
async fn implementer_whose_host_closed_before_its_first_input(slice: &Slice) {
    author_resting(slice).await;
    gate(&slice.domain, 0);
    stopped_at(slice, Phase::ContextReady).await;
    for text in WAITING {
        slice.run(&system(), text, Command::TellNode { task_id: TASK.into(), text: text.into(), from_user: true, answers: None });
    }
    slice.hosts.hosts.mute_next_host();
    gate(&slice.domain, 6);
    let home = slice.domain.home().to_path_buf();
    crate::admission::pass(&*slice.domain, &home).await.unwrap();
    crate::provider_transition::pass(&runtime(&slice.domain)).await;
    let live = slice.hosts.hosts.live();
    let [folder] = &live[..] else { panic!("one host runs, the implementer's: {live:?}") };
    slice.hosts.hosts.served(folder).unwrap().end(std::os::unix::process::ExitStatusExt::from_raw(9));
}

/// Looks at the change of role until it ends, and checks that one host took it with every message.
async fn one_host_takes_the_change(slice: &Slice, starts_before: usize) {
    let task = TaskId::from(TASK);
    let mut changed = slice.domain.subscribe();
    let ended = async {
        while !(stage_steps(slice).iter().any(|step| step == "done") && WAITING.iter().all(|text| slice.prompts().iter().any(|prompt| prompt.contains(text)))) {
            crate::provider_transition::pass(&runtime(&slice.domain)).await;
            let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), ended).await.unwrap_or_else(|_| panic!("the change of role never ended: {:?}", stage_steps(slice)));
    let prompts = slice.prompts();
    for text in WAITING {
        assert_eq!(prompts.iter().map(|prompt| prompt.matches(text).count()).sum::<usize>(), 1, "«{text}» reaches the implementer once: {prompts:?}");
    }
    assert_eq!(slice.starts().len() - starts_before, 1, "one Claude starts for the implementer: {:?}", slice.starts());
    let state = slice.domain.state().unwrap();
    assert!(state.tasks[&task].pending_selection.is_none() && state.tasks[&task].stages.handover.is_none(), "{:?}", stage_steps(slice));
    assert!(state.tasks[&task].owns_slot());
    assert!(state.open_user_card(&task).is_none(), "the user has no card about it");
}

// spec: finished-checks/alondra-step/change-of-agent-nobody-takes [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_role_whose_host_closes_before_its_first_input_is_taken_by_one_other_host() {
    let slice = Slice::new();
    let starts = slice.starts().len() + 1;
    implementer_whose_host_closed_before_its_first_input(&slice).await;
    one_host_takes_the_change(&slice, starts).await;
    slice.domain.stop_sdk_owners();
}

// spec: finished-checks/alondra-step/stored-stuck-tasks-go-on [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_role_stored_with_no_host_since_is_taken_when_alondra_starts() {
    let slice = Slice::new();
    let starts = slice.starts().len() + 1;
    implementer_whose_host_closed_before_its_first_input(&slice).await;
    slice.domain.stop_sdk_owners();
    slice.run(&system(), "start", Command::RecoverStoppedTasks { release: "0.3.108".into() });
    one_host_takes_the_change(&slice, starts).await;
    slice.domain.stop_sdk_owners();
}
