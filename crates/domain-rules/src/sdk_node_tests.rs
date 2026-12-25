// implements: task-flow
//! A node of the Agent SDK is what its task's lifecycle says: every reader (the orchestrator's
//! `node` and `tasks_in_progress`, the screens and the gate) counts its task the same, its phase
//! never moves, and a pause the gate holds it in lives in its task's lifecycle.
use super::lifecycle_cache_tests::{run, step, three_tasks, Step};
use super::lifecycle_tests::{assert_aggregate_rules, exec, must, task, user, world};
use super::*;
use alondra_domain::{Capacity, LiveState};
use proptest::prelude::*;

pub(super) const SDK: &str = "s-task";
pub(super) const NODE: &str = "c";

#[test]
fn only_a_closed_and_reopened_task_can_choose_a_new_native_provider_and_account() {
    use alondra_core::accounts::{AccountId, AccountKey, Provider};

    let mut s = world();
    task(&mut s, "planned", None);
    assert_eq!(s.pending_reopening(&"planned".into()), None);
    assert_eq!(s.pending_reopening(&"missing".into()), None);

    let mut s = three_tasks();
    let id = TaskId::from(SDK);
    assert_eq!(s.pending_reopening(&id), None, "an active execution cannot use reopening's exception");
    must(&mut s, user(), Command::CancelTask { task_id: id.clone(), reason: None });
    assert_eq!(s.pending_reopening(&id), None);
    must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: id.clone(), end: NodeEnd::Closed, agent_id: Some(NODE.into()) });
    assert_eq!(s.pending_reopening(&id), None, "a closed task has not yet been reopened");
    must(&mut s, user(), Command::ReopenTask { task_id: id.clone() });
    let reopened = s.lifecycle_journal[&id].iter().rev().find_map(|record| match record {
        LifecycleRecord::Reopened { input } => Some(input.as_str()),
        _ => None,
    }).unwrap();
    assert_eq!(s.pending_reopening(&id), Some(reopened));
    assert!(s.tasks[&id].agent_id.is_none());
    assert_aggregate_rules(&s);

    must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "fresh".into(), name: "Fresh".into(), at: 1 });
    let account = AccountId::parse("work").unwrap();
    let admit = |provider, account, instance: &str| Command::AdmitExecution {
        provider, task_id: id.clone(), agent_id: "fresh".into(), conversation: "fresh-codex-conversation".into(),
        instance: instance.into(), host: "sdk-host".into(), model: None, account, leaves_limit: None,
    };
    must(&mut s, Actor::System, admit(Provider::Codex, Some(account.clone()), "first"));
    assert_eq!(s.tasks[&id].account_key(), AccountKey::new(Provider::Codex, account.clone()));
    assert_eq!(s.tasks[&id].agent_id, Some("fresh".into()));
    assert_eq!(s.pending_reopening(&id), None, "the first admission consumes the reopening");
    for (provider, account) in [(Provider::Claude, Some(account)), (Provider::Codex, None)] {
        let revision = s.revision;
        let journal = s.lifecycle_journal.clone();
        assert_eq!(exec(&mut s, Actor::System, admit(provider, account, "rejected")).unwrap_err().code, "active_account_immutable");
        assert_eq!(s.revision, revision);
        assert_eq!(s.lifecycle_journal, journal);
        assert_eq!(s.pending_reopening(&id), None);
    }
    assert_aggregate_rules(&s);
    must(&mut s, Actor::System, Command::ReleaseTask { task_id: id.clone(), reason: "The host ended".into(), relaunch: Relaunch::ByItself, cwd: None });
    assert_eq!(s.pending_reopening(&id), None, "releasing the new execution cannot reuse the old reopening");
    assert_eq!(exec(&mut s, Actor::System, admit(Provider::Claude, None, "after-release")).unwrap_err().code, "active_account_immutable");
    assert_aggregate_rules(&s);
}

/// F-LIFE-2: the user kept the SDK node open when Alondra closed the task. Reopened, the task gets
/// no execution on that node that no host runs: it waits with no node for the gate, whose new SDK
/// execution resumes the saved session and is heard.
#[test]
fn a_task_reopened_with_its_sdk_node_kept_by_the_user_waits_for_a_new_execution_that_is_heard() {
    let mut s = three_tasks();
    let id = TaskId::from(SDK);
    must(&mut s, user(), Command::CancelTask { task_id: id.clone(), reason: None });
    must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: id.clone(), end: NodeEnd::KeptByUser, agent_id: Some(NODE.into()) });
    must(&mut s, user(), Command::ReopenTask { task_id: id.clone() });
    let task = &s.tasks[&id];
    assert_eq!((task.state, task.started, task.agent_id.clone()), (TaskState::NotStarted, false, None), "it waits for a new execution");
    assert!(s.lifecycle_of(&id).unwrap().execution().is_none(), "no execution that no host runs");
    assert!(s.pending_reopening(&id).is_some(), "the gate's start resumes the saved session");
    must(&mut s, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: id.clone(), agent_id: NODE.into(),
        conversation: "conversation".into(), instance: "after-reopen".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None });
    let generation = s.lifecycle_of(&id).unwrap().execution().unwrap().generation();
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: id.clone(), generation, facts: vec![RuntimeObservation::ResourceAvailable] });
    assert_eq!(s.tasks[&id].agent_id, Some(NODE.into()));
    assert_aggregate_rules(&s);
}

/// A cancelled task has nothing left to go on with: the card that asked how it goes on after its
/// host ended closes with the cancel, instead of asking the user about a task that no longer runs.
#[test]
fn cancelling_a_task_closes_the_card_that_asks_how_it_goes_on_after_its_host_ended() {
    let mut s = three_tasks();
    for (n, act) in [Act::HostEnded, Act::Task(Step::TakeInput), Act::Task(Step::Cancel(2)), Act::Task(Step::NodeEnded(2))].iter().enumerate() {
        perform(&mut s, act, n);
    }
    assert_eq!(s.tasks[&TaskId::from(SDK)].state, TaskState::Cancelled);
    let cards: Vec<(InteractionId, bool)> = s.interactions.values().filter(|i| i.id.0.starts_with(SESSION_ENDED_PREFIX)).map(|i| (i.id.clone(), i.withdrawn)).collect();
    assert!(!cards.is_empty(), "the host's end asked how the task goes on");
    assert!(cards.iter().all(|(_, withdrawn)| *withdrawn), "a card still asks about the cancelled task: {cards:?}");
}

#[derive(Clone, Debug)]
pub(super) enum Act {
    Task(Step),
    Pause { by_user: bool },
    DiskPause,
    Resume,
    /// The gate ends a pause for the disk without telling the node anything first.
    ResumeAlone,
    HostEnded,
    Interrupt,
    /// The user sends the delivery back.
    SendBack,
    /// Codex cuts the turn by itself: unexplained, its reviewer, or a failure that passes.
    Cut(u8),
    /// The clock looks at the waits after failures that pass a minute later.
    RetryDue,
}

pub(super) fn act() -> impl Strategy<Value = Act> {
    prop_oneof![
        4 => step().prop_map(Act::Task),
        1 => any::<bool>().prop_map(|by_user| Act::Pause { by_user }),
        1 => Just(Act::DiskPause),
        1 => Just(Act::Resume),
        1 => Just(Act::ResumeAlone),
        1 => Just(Act::HostEnded),
        1 => Just(Act::Interrupt),
        1 => Just(Act::SendBack),
        2 => (0u8..3).prop_map(Act::Cut),
        1 => Just(Act::RetryDue),
    ]
}

fn disk_pause(since: Millis) -> Pause {
    Pause { reason: PauseReason::Disk, since, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false }
}

fn pause(by_user: bool, since: Millis) -> Pause {
    let reason = if by_user { PauseReason::ByUser } else { PauseReason::Declared { reason: "The build queue is full".into() } };
    Pause { reason, since, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false }
}

/// What the gate does: it pauses the node, and resumes it by telling it how it goes on first.
pub(super) fn perform(s: &mut DomainState, act: &Act, n: usize) {
    let at = 1_000 + n as Millis;
    let _ = match act {
        Act::Task(step) => run(s, step, n).map(drop),
        Act::Pause { by_user } => exec(s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Paused { pause: pause(*by_user, at) } }).map(drop),
        Act::DiskPause => exec(s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Paused { pause: disk_pause(at) } }).map(drop),
        Act::Resume => {
            let _ = exec(s, Actor::System, Command::TellNode { task_id: SDK.into(), text: format!("Carry on {n}"), from_user: false, answers: None });
            exec(s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Resumed }).map(drop)
        }
        Act::ResumeAlone => exec(s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Resumed }).map(drop),
        Act::SendBack => {
            let Some(delivery) = s.tasks[&TaskId::from(SDK)].final_presentation.clone() else { return };
            exec(s, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: delivery,
                targets: vec![DeliveryTarget::Text { text: "Done".into() }], body: "Do it again".into(), instruction: Instruction::Changes }).map(drop)
        }
        Act::HostEnded => {
            let Ok(generation) = s.lifecycle_of(&SDK.into()).map(|lifecycle| lifecycle.generation()) else { return };
            exec(s, Actor::System, Command::RecordHostEnded { task_id: SDK.into(), generation, resumes: false, by_alondra: false, ended_work: vec![], end: None }).map(drop)
        }
        Act::Interrupt => exec(s, Actor::System, Command::InterruptTurn { agent_id: NODE.into() }).map(drop),
        Act::Cut(kind) => {
            let Ok(generation) = s.lifecycle_of(&SDK.into()).map(|lifecycle| lifecycle.generation()) else { return };
            let turn = s.lifecycle_journal[&TaskId::from(SDK)].iter().rev().find_map(|record| match record {
                LifecycleRecord::TurnStarted { turn, .. } => Some(turn.clone()),
                _ => None,
            }).unwrap_or_else(|| "turn-none".into());
            let cut = match kind {
                0 => NativeCut::Unexplained,
                1 => NativeCut::Reviewer { denied: vec!["make deploy".into()] },
                _ => NativeCut::Transient { code: "serverOverloaded".into() },
            };
            exec(s, Actor::System, Command::RecordNativeCut { task_id: SDK.into(), generation, turn, cut, at }).map(drop)
        }
        Act::RetryDue => exec(s, Actor::System, Command::RetryNativeTurns { now: at + 60_000 }).map(drop),
    };
}

/// Every reader of the SDK task, against its lifecycle's `LiveState`.
fn agree(s: &DomainState) -> Result<(), String> {
    let agent = AgentId::from(NODE);
    let task = &s.tasks[&TaskId::from(SDK)];
    let phase = s.node_phase(&agent).cloned();
    if !matches!(phase, Some(NodePhase::ThroughSdk | NodePhase::Closed)) {
        return Err(format!("the phase of a node of the Agent SDK moved: {phase:?}"));
    }
    let live = s.live_state(&task.id);
    let open = !task.state.terminal() && task.state != TaskState::Closing && !task.archived;
    if open && task.agent_id.is_some() && s.task_activity(task) != live.clone().map(TaskActivity::Live) {
        return Err(format!("the task's activity {:?} is not its LiveState {live:?}", s.task_activity(task)));
    }
    let index = ReadIndex::build(s);
    if index.task(&task.id).map(|read| &read.live) != Some(&live) {
        return Err(format!("the screens read {:?}, the lifecycle says {live:?}", index.task(&task.id).map(|read| &read.live)));
    }
    let node = s.sdk_live(&agent);
    if task.agent_id.as_ref() == Some(&agent) && !task.over() && node != live {
        return Err(format!("the orchestrator's node reads {node:?}, the task says {live:?}"));
    }
    let slot = s.slots().contains(&agent);
    if slot != (task.agent_id.as_ref() == Some(&agent) && !task.state.terminal() && task_holds_slot(s, &task.id)) {
        return Err(format!("the gate counts a slot ({slot}) its task does not ({live:?})"));
    }
    let delivered_turn = matches!(&live, Some(LiveState::WaitingUser(cards)) if cards.iter().all(|card| task.final_presentation.as_ref() == Some(card)));
    if slot && !matches!(live, Some(LiveState::Working(_) | LiveState::WaitingCapacity(Capacity::Gate))) && !delivered_turn && !s.delivers_an_answer(&task.id) {
        return Err(format!("a node with a slot is {live:?}"));
    }
    if slot && s.node_waits_on_user(&agent) && !s.delivers_an_answer(&task.id) {
        return Err(format!("a node that waits on the user holds a slot ({live:?})"));
    }
    let open_pause_cards: Vec<InteractionId> = s.interactions.values().filter(|i| s.node_pause_card(&i.id) && s.open(i)).map(|i| i.id.clone()).collect();
    let held_pause_cards: Vec<InteractionId> = s.lifecycle_of(&task.id).map(|lifecycle| lifecycle.cards().into_iter()
        .filter(|(card, reason)| *reason == alondra_domain::WaitReason::Pause && s.node_pause_card(card)).map(|(card, _)| card.clone()).collect()).unwrap_or_default();
    if open_pause_cards != held_pause_cards {
        return Err(format!("open pause cards {open_pause_cards:?} are not the pause the lifecycle holds {held_pause_cards:?}"));
    }
    let pause = s.node_pause(&agent);
    if s.paused_nodes().contains_key(&agent) != pause.is_some() {
        return Err("the gate's pauses and the node's pause disagree".into());
    }
    if let Some(pause) = &pause {
        let held = match &pause.reason {
            PauseReason::ByUser => matches!(&live, Some(LiveState::WaitingUser(cards)) if cards.iter().any(|card| card.0.starts_with(NODE_PAUSE_PREFIX))),
            _ => matches!(live, Some(LiveState::WaitingCapacity(Capacity::Machine | Capacity::Disk)) | Some(LiveState::WaitingUser(_))),
        };
        if !held || slot {
            return Err(format!("a paused node is {live:?} with a slot {slot}"));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn every_reader_counts_a_task_of_the_agent_sdk_as_its_lifecycle_says(acts in prop::collection::vec(act(), 1..60)) {
        let mut s = three_tasks();
        prop_assert_eq!(agree(&s), Ok(()));
        for (n, act) in acts.iter().enumerate() {
            let paused = s.node_pause(&NODE.into()).is_some();
            let by_user = matches!(s.node_pause(&NODE.into()), Some(Pause { reason: PauseReason::ByUser, .. }));
            perform(&mut s, act, n);
            prop_assert_eq!(agree(&s), Ok(()), "after {:?} in {:?}", act, acts);
            if by_user && matches!(act, Act::Pause { .. } | Act::DiskPause | Act::Interrupt) {
                prop_assert!(matches!(s.node_pause(&NODE.into()), Some(Pause { reason: PauseReason::ByUser, .. })), "only the user's resume lifts their pause: {:?}", acts);
            }
            if paused && matches!(act, Act::Resume | Act::ResumeAlone) {
                prop_assert_eq!(s.node_pause(&NODE.into()), None, "the gate's resume always ends its pause: {:?}", acts);
                let lifecycle = s.lifecycle_of(&SDK.into()).unwrap();
                prop_assert!(!s.stranded(&SDK.into(), &lifecycle), "the end of a pause leaves the node something to go on with: {:?}", acts);
            }
        }
    }
}

/// The same for the wait for the machine a node declared itself: the user's pause takes its place.
#[test]
fn the_users_pause_over_a_wait_for_the_machine_is_recorded_and_only_their_resume_lifts_it() {
    let mut s = three_tasks();
    let agent = AgentId::from(NODE);
    must(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Paused { pause: pause(false, 5) }});
    assert!(matches!(s.node_next(&agent, &NodeEvent::Paused { pause: pause(true, 6) }), Ok(Some(_))), "the gate is told the user's pause takes its place");
    assert!(matches!(s.node_next(&agent, &NodeEvent::Paused { pause: pause(false, 7) }), Ok(None)), "a pause of Alondra's over one is nothing to do");
    must(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Paused { pause: pause(true, 6) }});
    assert_eq!(s.node_pause(&agent).map(|pause| (pause.reason, pause.since)), Some((PauseReason::ByUser, 6)));
    assert!(matches!(s.node_next(&agent, &NodeEvent::Paused { pause: pause(true, 8) }), Ok(None)), "a second pause of the user's is nothing to do");
    assert_eq!(agree(&s), Ok(()));
}

/// 17 Nov, t-musts-scopes-gaps: a pause of the gate held the node when the user paused it, and the
/// user's pause was lost. It takes the gate's place, and the user's resume is what lifts it.
#[test]
fn the_users_pause_over_a_pause_of_the_gate_is_recorded_and_only_their_resume_lifts_it() {
    let mut s = three_tasks();
    let agent = AgentId::from(NODE);
    must(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Paused { pause: disk_pause(5) }});
    must(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Paused { pause: pause(true, 6) }});
    assert_eq!(s.node_pause(&agent).map(|pause| (pause.reason, pause.since)), Some((PauseReason::ByUser, 6)));
    assert!(!s.turn_passes_gate(&SDK.into()), "no turn is given to a node the user paused");
    assert_eq!(agree(&s), Ok(()));
    assert!(exec(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Paused { pause: disk_pause(7) }}).is_err(), "nothing of Alondra's pauses it over the user's");
    assert_eq!(s.node_pause(&agent).map(|pause| pause.reason), Some(PauseReason::ByUser));
    must(&mut s, Actor::System, Command::TellNode { task_id: SDK.into(), text: "Carry on".into(), from_user: false, answers: None });
    must(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Resumed });
    assert_eq!(s.node_pause(&agent), None);
    assert_eq!(agree(&s), Ok(()));
}

/// A node delivers, is told something while its delivery waits for review (before or after the
/// turn that presented it ends), and pauses before it takes it up: it reads paused, never at
/// work, and holds no slot.
#[test]
fn a_node_paused_with_a_message_on_its_delivery_is_not_at_work() {
    let told_after_the_turn = [Act::Task(Step::Deliver(2)), Act::Task(Step::TurnEnded), Act::Task(Step::Tell)];
    let told_inside_the_turn = [Act::Task(Step::Deliver(2)), Act::Resume, Act::Task(Step::TurnEnded)];
    for (told, by_user) in [told_inside_the_turn, told_after_the_turn].into_iter().flat_map(|told| [false, true].map(|by_user| (told.clone(), by_user))) {
        let mut s = three_tasks();
        let acts = told.into_iter().chain([Act::Pause { by_user }]).collect::<Vec<_>>();
        for (n, act) in acts.iter().enumerate() {
            perform(&mut s, act, n);
            assert_eq!(agree(&s), Ok(()), "after {act:?} in {acts:?}");
        }
        assert!(s.node_pause(&NODE.into()).is_some(), "the node is paused after {acts:?}");
    }
}

/// The user pauses a node of the Agent SDK at work: its task's lifecycle holds it, not its phase,
/// and its own words resume it with what it was told.
#[test]
fn a_pause_of_a_node_of_the_agent_sdk_lives_in_its_task_s_lifecycle() {
    let mut s = three_tasks();
    let agent = AgentId::from(NODE);
    assert_eq!(s.node_phase(&agent), Some(&NodePhase::ThroughSdk));
    assert!(s.slots().contains(&agent), "its turn takes a slot");
    must(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Paused { pause: pause(true, 5) }});
    assert_eq!(s.node_phase(&agent), Some(&NodePhase::ThroughSdk), "no event moves its phase");
    assert_eq!(s.node_pause(&agent).map(|pause| (pause.reason, pause.since)), Some((PauseReason::ByUser, 5)));
    assert!(matches!(s.live_state(&SDK.into()), Some(LiveState::WaitingUser(cards)) if cards.first().0.starts_with(NODE_PAUSE_PREFIX)));
    assert!(!s.slots().contains(&agent), "a paused node takes no slot");
    run(&mut s, &Step::TurnEnded, 0).unwrap();
    assert!(matches!(s.live_state(&SDK.into()), Some(LiveState::WaitingUser(cards)) if cards.iter().all(|card| card.0.starts_with(NODE_PAUSE_PREFIX))),
        "its interrupted turn ends on the pause, with no card that asks how it goes on");
    must(&mut s, Actor::System, Command::TellNode { task_id: SDK.into(), text: "Go on".into(), from_user: false, answers: None });
    must(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Resumed});
    assert!(matches!(s.lifecycle_journal[&TaskId::from(SDK)].last(), Some(LifecycleRecord::PauseEnded { .. })), "what it was told is what it goes on with");
    assert_eq!(s.node_pause(&agent), None);
    assert_eq!(s.live_state(&SDK.into()), Some(LiveState::Working(alondra_domain::Worker::Alondra(alondra_domain::Step::Delivering))));
    assert_eq!(s.node_phase(&agent), Some(&NodePhase::ThroughSdk));
}

/// 4 Nov, t-oss-9-export: the disk fell under its floor while the node built, so the gate held its
/// next turn. The turn it ran ended, then its host did, with nothing told. Once the disk had room
/// the gate ended the pause with nothing new to tell, the lifecycle refused it every minute, and
/// the task stayed paused at the head of the queue. The pause now ends by telling the node to
/// carry on, in the same session.
#[test]
fn a_disk_pause_the_node_rested_through_ends_by_telling_it_to_carry_on_in_the_same_session() {
    for interrupted in [false, true] {
        for held_pause in [disk_pause(5), pause(true, 5), pause(false, 5)] {
            for ending in 0..3 {
                let host_ended = ending != 0;
                let mut s = three_tasks();
                let agent = AgentId::from(NODE);
                must(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Paused { pause: held_pause.clone() }});
                if interrupted {
                    must(&mut s, Actor::System, Command::InterruptTurn { agent_id: NODE.into() });
                }
                if ending == 2 {
                    if !interrupted {
                        must(&mut s, Actor::System, Command::InterruptTurn { agent_id: NODE.into() });
                    }
                    let lifecycle = s.lifecycle_of(&SDK.into()).unwrap();
                    let generation = lifecycle.generation();
                    let turn = s.lifecycle_journal[&TaskId::from(SDK)].iter().rev().find_map(|record| match record {
                        LifecycleRecord::TurnStarted { turn, .. } => Some(turn.clone()),
                        _ => None,
                    }).unwrap();
                    must(&mut s, Actor::System, Command::RecordInterruptAccepted { task_id: SDK.into(), generation, turn });
                    must(&mut s, user(), Command::ForceStopTurn { agent_id: NODE.into() });
                } else {
                    run(&mut s, &Step::TurnEnded, 0).unwrap();
                }
                if host_ended {
                    let generation = s.lifecycle_of(&SDK.into()).unwrap().generation();
                    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: SDK.into(), generation, resumes: false, by_alondra: false, ended_work: vec![], end: None });
                }
                let lifecycle = s.lifecycle_of(&SDK.into()).unwrap();
                let card = s.lifecycle_journal[&TaskId::from(SDK)].iter().rev().find_map(|record| match record {
                    LifecycleRecord::Paused { card, .. } => Some(card.clone()),
                    _ => None,
                }).unwrap();
                assert!(lifecycle.advanced(lifecycle.revision(), alondra_domain::Event::EndPause { card }).is_err(), "nothing waits for the resting node");
                let session = lifecycle.execution().cloned();

                must(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Resumed});
                assert_eq!(s.node_pause(&agent), None, "the pause ended (host ended: {host_ended})");
                let Some(LifecycleRecord::Resumed { text: Some(text), .. }) = s.lifecycle_journal[&TaskId::from(SDK)].last() else { panic!("{:?}", s.lifecycle_journal[&TaskId::from(SDK)].last()) };
                assert!(text.to_ascii_lowercase().contains("carry on with your task"), "{text}");
                let lifecycle = s.lifecycle_of(&SDK.into()).unwrap();
                assert_eq!(lifecycle.pending_inputs().len(), 1, "the node is told to carry on");
                assert_eq!(lifecycle.execution().cloned(), session, "in the same session");
                assert!(!s.paused_nodes().contains_key(&agent));
                assert_aggregate_rules(&s);
            }
        }
    }
}

/// A node's own wait for the machine is a wait on capacity, which the gate ends.
#[test]
fn a_node_of_the_agent_sdk_that_waits_for_the_machine_waits_on_capacity() {
    let mut s = three_tasks();
    must(&mut s, Actor::System, Command::MoveNode { agent_id: NODE.into(), event: NodeEvent::Paused { pause: pause(false, 5) }});
    assert_eq!(s.live_state(&SDK.into()), Some(LiveState::WaitingCapacity(Capacity::Machine)));
    assert!(matches!(s.node_pause(&NODE.into()).map(|pause| pause.reason), Some(PauseReason::Declared { .. })));
    assert_eq!(s.waiting_on(&SDK.into()), Some(RecordedWait::Machine), "its task's lifecycle explains what it waits for");
}

#[test]
fn a_message_to_a_task_with_no_node_waits_in_order_for_the_node_that_starts_it() {
    let mut s = world();
    task(&mut s, "queued", None);
    let id = TaskId::from("queued");
    for text in ["Use the new API", "Then update the docs"] {
        must(&mut s, Actor::System, Command::TellNode { task_id: id.clone(), text: text.into(), from_user: true, answers: None });
    }
    assert!(s.tasks[&id].agent_id.is_none(), "telling it starts no node");
    assert_aggregate_rules(&s);
    let told: Vec<(String, String)> = s.lifecycle_journal[&id].iter().filter_map(|record| match record {
        LifecycleRecord::Told { input, text: Some(text), .. } => Some((input.clone(), text.clone())),
        _ => None,
    }).collect();
    assert_eq!(told.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>(), ["Use the new API", "Then update the docs"], "kept on the task");
    must(&mut s, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: id.clone(), agent_id: "a".into(),
        conversation: "conversation".into(), instance: "instance".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None });
    let LifecycleRecord::Planned { input: planned } = s.lifecycle_journal[&id][0].clone() else { panic!("planned first") };
    let pending = |s: &DomainState| s.lifecycle_of(&id).unwrap().pending_inputs().into_iter().map(|input| input.as_str().to_owned()).collect::<Vec<_>>();
    assert_eq!(pending(&s), [planned.clone(), told[0].0.clone(), told[1].0.clone()], "the node starts with its plan, then what it was told, in order");
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: id.clone(), generation: 1, facts: vec![
        RuntimeObservation::ResourceAvailable,
        RuntimeObservation::TurnStarted { turn: "turn-1".into(), input: planned },
        RuntimeObservation::InputConsumed { input: told[0].0.clone() },
        RuntimeObservation::InputConsumed { input: told[1].0.clone() },
    ] });
    assert!(pending(&s).is_empty(), "each message reaches the node once");
    assert_aggregate_rules(&s);
}

#[test]
fn a_user_message_to_a_closing_task_with_no_node_is_refused_at_commit() {
    let mut s = world();
    task(&mut s, "queued", None);
    let before_cancel = s.revision;
    must(&mut s, user(), Command::CancelTask { task_id: "queued".into(), reason: None });
    assert!(!s.tasks[&TaskId::from("queued")].state.terminal(), "cleanup has not ended yet");
    let journal = s.lifecycle_journal.clone();
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: s.data_epoch.clone(),
        command_id: "late-message".into(), expected_revision: s.revision,
        command: Command::TellNode { task_id: "queued".into(), text: "Too late".into(), from_user: true, answers: None },
    };
    assert!(s.revision > before_cancel, "cancellation can commit after the sender read the task");
    assert_eq!(s.execute(&Actor::System, &envelope).unwrap_err().code, "task_not_active");
    assert_eq!(s.lifecycle_journal, journal, "no undeliverable input is kept");
    assert_aggregate_rules(&s);
}
