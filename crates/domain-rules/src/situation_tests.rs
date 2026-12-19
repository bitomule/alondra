//! Every task shows one of seven situations, decided once: «needs you» only for a card the inbox
//! lists, «working» only for a turn or work of its own, and a slot only for work or a step to it.
use super::lifecycle_tests::{exec, node, user};
use super::sdk_node_tests::{act, perform, Act, NODE, SDK};
use super::lifecycle_cache_tests::three_tasks;
use super::*;
use alondra_domain::{Await, FinishIntent, Owner, Party, TaskPhase, WaitReason};
use proptest::prelude::*;

#[derive(Clone, Debug)]
pub(super) enum Move {
    Sdk(Act),
    /// The SDK node asks two questions together, as one group.
    AskGrouped,
    /// The user snoozes the first open card of the SDK task.
    Snooze,
    /// Its execution is released and the gate admits a new one, which starts.
    Relaunch,
    /// The SDK node asks the orchestrator something and goes on with its turn.
    AskOrchestrator,
}

pub(super) fn moves() -> impl Strategy<Value = Move> {
    prop_oneof![
        8 => act().prop_map(Move::Sdk),
        1 => Just(Move::AskGrouped),
        1 => Just(Move::Snooze),
        1 => Just(Move::Relaunch),
        1 => Just(Move::AskOrchestrator),
    ]
}

pub(super) fn apply(s: &mut DomainState, step: &Move, n: usize) {
    match step {
        Move::Sdk(act) => perform(s, act, n),
        Move::AskGrouped => {
            let options = vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }];
            for index in 1..=2 {
                let mut card = CardSpec::question("Choose the way", &options);
                card.group = Some(QuestionGroup { id: format!("group-{n}"), index, total: 2 });
                let _ = exec(s, node(NODE), Command::AskQuestion {
                    attachments: vec![], interaction_id: format!("grouped-{n}-{index}").into(), scope: Scope::Task { task_id: SDK.into() },
                    recipient: Recipient::User, body: "Which way?".into(), blocking: true, options: options.clone(), card,
                });
            }
        }
        Move::AskOrchestrator => {
            let options = vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }];
            let _ = exec(s, node(NODE), Command::AskQuestion {
                attachments: vec![], interaction_id: format!("to-orchestrator-{n}").into(), scope: Scope::Task { task_id: SDK.into() },
                recipient: Recipient::Orchestrator, body: "Is the other task done?".into(), blocking: false, options: options.clone(),
                card: CardSpec::question("Is the other task done?", &options),
            });
        }
        Move::Relaunch => {
            let _ = exec(s, Actor::System, Command::ReleaseTask { task_id: SDK.into(), reason: "The host ended".into(), relaunch: Relaunch::ByItself, cwd: None });
            let _ = exec(s, Actor::System, Command::AdmitExecution {
                provider: alondra_core::accounts::Provider::Claude, task_id: SDK.into(), agent_id: NODE.into(), conversation: format!("conversation-{SDK}"),
                instance: format!("relaunch-{n}"), host: "sdk-host".into(), model: None, account: None, leaves_limit: None,
            });
        }
        Move::Snooze => {
            let Some(card) = s.interactions.values()
                .find(|i| i.scope == Scope::Task { task_id: SDK.into() } && i.recipient == Recipient::User && s.open(i))
                .map(|i| i.id.clone()) else { return };
            let _ = exec(s, user(), Command::SnoozeCard { interaction_id: card, until: 1_000_000 + n as i64, now: 1_000 + n as i64 });
        }
    }
}

fn histories() -> impl Strategy<Value = Vec<Move>> {
    prop::collection::vec(moves(), 1..60)
}

/// Runs `check` on the state after each move of `history`.
fn each_state(history: &[Move], mut check: impl FnMut(&DomainState, &ReadIndex) -> Result<(), String>) -> Result<(), TestCaseError> {
    let mut s = three_tasks();
    for (n, step) in history.iter().enumerate() {
        apply(&mut s, step, n);
        let index = ReadIndex::build(&s);
        check(&s, &index).map_err(|why| TestCaseError::fail(format!("{why} after {step:?} in {history:?}")))?;
    }
    Ok(())
}

fn situation(index: &ReadIndex, task: &TaskId) -> Situation {
    index.task(task).expect("every task has a reading").situation
}

fn listed(s: &DomainState, index: &ReadIndex, card: &InteractionId) -> bool {
    let shown = |id: &InteractionId| index.waiting_card(id).is_some() || index.snoozed_card(id).is_some();
    shown(card) || s.interactions.get(card).and_then(|i| i.card.group.as_ref()).is_some_and(|group| {
        s.interactions.values().filter(|i| i.card.group.as_ref().is_some_and(|other| other.id == group.id)).any(|i| shown(&i.id))
    })
}

/// The cards a task's lifecycle waits on the user for: its own cards but a pause, which reads
/// paused, the question its last turn ended on, and its delivery while that waits for a review the
/// user has not given yet.
fn cards_waited_on(s: &DomainState, task: &TaskId, lifecycle: &alondra_domain::TaskLifecycle) -> Vec<InteractionId> {
    let mut cards: Vec<InteractionId> = lifecycle.cards().into_iter()
        .filter(|(card, reason)| *reason != WaitReason::Pause && lifecycle.card_owner(card) == Some(Owner::User))
        .map(|(card, _)| card.clone())
        .collect();
    if let Some(Await::User(card)) = lifecycle.awaits() {
        cards.push(card.clone());
    }
    if cards.is_empty() && lifecycle.phase() == TaskPhase::Delivered && s.task_handed_back(task).is_none() {
        cards.extend(lifecycle.delivery().cloned());
    }
    cards
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, failure_persistence: None, rng_seed: proptest::test_runner::RngSeed::Fixed(9), ..ProptestConfig::default() })]

    #[test]
    fn every_open_task_is_in_one_of_seven_situations(history in histories()) {
        each_state(&history, |s, index| {
            for task in s.tasks.values() {
                let shown = situation(index, &task.id);
                let cancelling = s.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.finishing_intent() == Some(FinishIntent::Cancel));
                if !task.state.terminal() && (shown == Situation::Finished || (shown == Situation::Cancelled && !cancelling)) {
                    return Err(format!("the open task {} ({:?}) reads {shown:?}", task.id, task.state));
                }
            }
            Ok(())
        })?;
    }

    #[test]
    fn needs_you_means_an_open_card_of_the_user(history in histories()) {
        each_state(&history, |s, index| {
            for task in s.tasks.values() {
                let read = index.task(&task.id).unwrap();
                let open_card = read.waits_for_user && !read.waits_for_review;
                if (read.situation == Situation::NeedsYou) != open_card {
                    return Err(format!("{} reads {:?} with cards {:?} (waits for the user {}, only the review {})",
                        task.id, read.situation, read.waiting, read.waits_for_user, read.waits_for_review));
                }
            }
            Ok(())
        })?;
    }

    #[test]
    fn every_card_a_task_waits_on_is_listed_in_the_inbox(history in histories()) {
        each_state(&history, |s, index| {
            for task in s.tasks.values().filter(|task| !task.archived) {
                let Ok(lifecycle) = s.lifecycle_of(&task.id) else { continue };
                if lifecycle.obligation().is_none_or(|obligation| obligation.party != Party::User) {
                    continue;
                }
                if let Some(card) = cards_waited_on(s, &task.id, &lifecycle).into_iter().find(|card| !listed(s, index, card)) {
                    return Err(format!("{} waits on card {card} that the inbox does not list", task.id));
                }
                if let Some(card) = &index.task(&task.id).unwrap().unlisted {
                    return Err(format!("{} reads card {card} as unlisted", task.id));
                }
            }
            Ok(())
        })?;
    }

    #[test]
    fn working_means_a_turn_or_work_of_its_own(history in histories()) {
        each_state(&history, |s, index| {
            let lifecycle = s.lifecycle_of(&SDK.into()).map_err(|error| error.message)?;
            match situation(index, &SDK.into()) {
                Situation::Working(Doing::Turn | Doing::AfterMerge) if lifecycle.turn().is_none() =>
                    Err(format!("it reads working on a turn with none running ({:?})", lifecycle.activity())),
                Situation::Working(Doing::Commands) if lifecycle.awaits() != Some(&alondra_domain::Await::Commands) =>
                    Err(format!("it reads working on commands while it awaits {:?}", lifecycle.awaits())),
                Situation::Working(Doing::OwnWork) if lifecycle.activity() != alondra_domain::ActivityView::OwnWork =>
                    Err(format!("it reads working in the background while it is {:?}", lifecycle.activity())),
                _ => Ok(()),
            }
        })?;
    }

    /// Every open task is counted in exactly one of inbox, working and queued, a task that ended in
    /// none, and the working count is the slots the gate counts in use.
    #[test]
    fn every_open_task_is_counted_once_and_working_is_the_slots_in_use(history in histories()) {
        each_state(&history, |s, index| {
            let counts = index.activity();
            let holds = |task: &Task| index.task(&task.id).is_some_and(|reading| reading.holds_slot);
            let ending = |task: &Task| matches!(situation(index, &task.id), Situation::Finished | Situation::Cancelled);
            let open = s.tasks.values().filter(|task| !task.state.terminal() && (holds(task) || !ending(task))).count() as u32;
            if counts.tasks() != open {
                return Err(format!("the header counts {} tasks ({counts:?}), {open} are open", counts.tasks()));
            }
            let holding: Vec<&Task> = s.tasks.values().filter(|task| holds(task)).collect();
            if counts.working != holding.len() as u32 {
                return Err(format!("the header counts {} working, {} tasks hold a slot", counts.working, holding.len()));
            }
            let waits_for_its_turn = |task: &Task| !alondra_domain_model::runs_commands(task) && s.waits_for_turn(&task.id);
            for task in s.tasks.values().filter(|task| !task.state.terminal()) {
                let in_gate = task.agent_id.as_ref().is_some_and(|agent| index.holds_slot(agent));
                if holds(task) != (in_gate && !waits_for_its_turn(task)) {
                    return Err(format!("{} holds a slot: {}, the gate counts its node: {in_gate}, it waits for its turn: {}", task.id, holds(task), waits_for_its_turn(task)));
                }
            }
            let for_you = s.tasks.values().filter(|task| !holds(task) && index.task(&task.id).is_some_and(TaskReading::for_you)).count() as u32;
            if counts.needs_you != for_you {
                return Err(format!("the header counts {} in the inbox, {for_you} tasks without a slot wait for the user", counts.needs_you));
            }
            Ok(())
        })?;
    }

    #[test]
    fn a_node_paused_for_disk_takes_no_slot_and_does_not_work(history in histories()) {
        let mut moves = history;
        moves.push(Move::Sdk(Act::DiskPause));
        each_state(&moves, |s, _| {
            let Some(pause) = s.node_pause(&NODE.into()) else { return Ok(()) };
            if s.slots().contains(&NODE.into()) {
                return Err(format!("it holds a slot while paused for {:?}", pause.reason));
            }
            Ok(())
        })?;
    }

    #[test]
    fn a_task_that_holds_a_slot_works_or_is_a_step_from_it(history in histories()) {
        each_state(&history, |s, index| {
            let through_sdk = |task: &Task| task.agent_id.as_ref().is_some_and(|agent| s.through_sdk(agent));
            for task in s.tasks.values().filter(|task| !task.state.terminal() && through_sdk(task) && task_holds_slot(&s, &task.id)) {
                let shown = situation(index, &task.id);
                if !matches!(shown, Situation::Working(_) | Situation::Waiting(WaitsFor::Step(AlondraStep::Starting | AlondraStep::Delivering | AlondraStep::Waking))) {
                    return Err(format!("{} holds a slot and reads {shown:?}", task.id));
                }
            }
            Ok(())
        })?;
    }

    #[test]
    fn the_header_the_live_activity_and_the_gate_count_the_same_tasks(history in histories()) {
        each_state(&history, |s, index| {
            for task in s.tasks.values().filter(|task| !task.state.terminal() && task.state != TaskState::Closing && task.wrap_up.asked_at.is_none()) {
                let Some(agent) = task.agent_id.as_ref().filter(|agent| s.through_sdk(agent) && s.node_pause(agent).is_none()) else { continue };
                let shown = situation(index, &task.id);
                let takes = matches!(shown, Situation::Working(_) | Situation::Waiting(WaitsFor::Step(AlondraStep::Starting | AlondraStep::Delivering | AlondraStep::Waking)))
                    && s.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.holds_slot());
                let counted = index.holds_slot(agent);
                if takes != counted {
                    return Err(format!("{} reads {shown:?} and its execution {} a slot, but the gate {} it", task.id,
                        if takes { "holds" } else { "holds no" }, if counted { "counts" } else { "does not count" }));
                }
            }
            Ok(())
        })?;
    }
}

/// The user asked for changes after the node's host ended: the lifecycle still holds the delivery
/// for review, but the card left the inbox, so the task waits for Alondra to hand the changes over.
#[test]
fn a_delivery_sent_back_with_its_host_gone_waits_for_alondra_not_the_user() {
    use super::lifecycle_cache_tests::Step as TaskStep;
    let mut s = three_tasks();
    for (n, act) in [Act::Task(TaskStep::Deliver(2)), Act::HostEnded, Act::SendBack].iter().enumerate() {
        perform(&mut s, act, n);
    }
    let index = ReadIndex::build(&s);
    let read = index.task(&SDK.into()).unwrap();
    assert_eq!(read.situation, Situation::Waiting(WaitsFor::Step(AlondraStep::Delivering)));
    assert_eq!(read.unlisted, None);
}

/// A delivery the user sent back with changes, whose node took the changes and then asked the
/// orchestrator something it must have answered before it goes on, is not «delivering»: the node
/// holds the changes and waits for that answer.
#[test]
fn a_node_that_took_the_changes_and_asks_the_orchestrator_is_not_delivering() {
    use super::lifecycle_cache_tests::{run, Step};
    let mut s = three_tasks();
    let task = TaskId::from(SDK);
    let asked = |s: &mut DomainState| exec(s, node(NODE), Command::AskQuestion {
        attachments: vec![], interaction_id: "to-orchestrator".into(), scope: Scope::Task { task_id: SDK.into() },
        recipient: Recipient::Orchestrator, body: "Split the follow-up?".into(), blocking: true,
        options: vec![QuestionOption { id: "split".into(), label: "Split it".into(), description: None },
            QuestionOption { id: "keep".into(), label: "Keep one task".into(), description: None }],
        card: CardSpec::derived(CardKind::Decide, "Decide whether to split the follow-up"),
    }).unwrap();
    run(&mut s, &Step::Deliver(2), 0).unwrap();
    apply(&mut s, &Move::Sdk(Act::SendBack), 1);
    run(&mut s, &Step::TakeInput, 2).unwrap();
    asked(&mut s);
    run(&mut s, &Step::TurnEnded, 3).unwrap();
    let index = ReadIndex::build(&s);
    assert_eq!(s.task_handed_back(&task), Some(Instruction::Changes));
    assert_eq!(situation(&index, &task), Situation::Waiting(WaitsFor::Step(AlondraStep::Answering)), "the node already took the changes and waits for the orchestrator");
    let owed = s.obligation_of(&task).expect("a live task owes something");
    assert_eq!((owed.party, owed.owed), (alondra_domain::Party::Alondra, alondra_domain::Owed::Answer), "the orchestrator owes the answer, not the user");
}

#[test]
fn a_paused_task_the_gate_queues_waits_for_a_slot_and_nothing_else_changes() {
    assert_eq!(Situation::Paused.queued_at_gate(true), Situation::Waiting(WaitsFor::Slot));
    assert_eq!(Situation::Paused.queued_at_gate(false), Situation::Paused);
    for other in [Situation::NeedsYou, Situation::Finished, Situation::Cancelled, Situation::Working(Doing::Turn),
        Situation::Waiting(WaitsFor::Disk), Situation::Delivered(Delivery::ForReview)] {
        assert_eq!(other.queued_at_gate(true), other);
    }
}

/// A task is working while it holds a slot, even with a card open; without one it is in the inbox when
/// it waits for the user and queued otherwise; once it ended it counts as nothing.
#[test]
fn a_task_counts_in_exactly_one_group() {
    use super::Tally::*;
    let index = ReadIndex::build(&three_tasks());
    let base = index.task(&SDK.into()).expect("the SDK task has a reading").clone();
    let read = |situation, holds_slot| TaskReading { situation, holds_slot, ..base.clone() };
    let waits = |waits| Situation::Waiting(waits);
    let cases = [
        (read(Situation::NeedsYou, false), Some(Inbox)),
        (read(Situation::NeedsYou, true), Some(Working)),
        (read(Situation::Working(Doing::Turn), true), Some(Working)),
        (read(Situation::Working(Doing::Commands), true), Some(Working)),
        (read(Situation::Working(Doing::Turn), false), Some(Queued)),
        (read(waits(WaitsFor::Slot), false), Some(Queued)),
        (read(waits(WaitsFor::Disk), false), Some(Queued)),
        (read(waits(WaitsFor::Tasks), false), Some(Queued)),
        (read(waits(WaitsFor::PlanReview), false), Some(Queued)),
        (read(waits(WaitsFor::Step(AlondraStep::Starting)), true), Some(Working)),
        (read(Situation::Paused, false), Some(Queued)),
        (read(Situation::Delivered(Delivery::Closing), false), Some(Queued)),
        (read(Situation::Cancelled, true), Some(Working)),
        (read(Situation::Finished, false), None),
        (read(Situation::Cancelled, false), None),
    ];
    for (reading, tally) in cases {
        assert_eq!(reading.tally(), tally, "{:?} holding a slot: {}", reading.situation, reading.holds_slot);
    }
}

/// The user answers the card the node's turn ended on: the card leaves the inbox at once, and until
/// the delivery outbox tells the node, the task waits for Alondra to hand it the answer, never for
/// the user on a card they can no longer see.
#[test]
fn an_answered_card_the_turn_still_waits_on_is_alondras_to_deliver() {
    use super::lifecycle_cache_tests::{run, Step};
    let mut s = three_tasks();
    for (n, step) in [Step::Ask(2), Step::TurnEnded, Step::Answer(2)].iter().enumerate() {
        run(&mut s, step, n).unwrap_or_else(|error| panic!("{step:?} was refused: {error}"));
    }
    let index = ReadIndex::build(&s);
    let read = index.task(&SDK.into()).unwrap();
    assert_eq!(read.unlisted, None);
    assert_eq!(read.situation, Situation::Waiting(WaitsFor::Step(AlondraStep::Delivering)));
    assert!(index.unlisted_waits().next().is_none());
}

/// The answer reaches whoever holds the task now (D05): a card the node asked before the task was
/// handed to a new node carries its answer to that node, never a refusal that drops it.
#[test]
fn an_answer_to_a_card_of_a_replaced_node_reaches_the_new_node() {
    use super::lifecycle_cache_tests::{run, Step};
    let mut s = three_tasks();
    for (n, step) in [Step::Ask(2), Step::TurnEnded, Step::Answer(2)].iter().enumerate() {
        run(&mut s, step, n).unwrap_or_else(|error| panic!("{step:?} was refused: {error}"));
    }
    exec(&mut s, Actor::System, Command::RegisterAgent { agent_id: "next".into(), name: "next".into(), at: 0 }).unwrap();
    exec(&mut s, Actor::System, Command::ReleaseTask { task_id: SDK.into(), reason: "The host ended".into(), relaunch: Relaunch::ByItself, cwd: None }).unwrap();
    exec(&mut s, Actor::System, Command::AdmitExecution {
        provider: alondra_core::accounts::Provider::Claude, task_id: SDK.into(), agent_id: "next".into(), conversation: format!("conversation-{SDK}"),
        instance: "next-instance".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None,
    }).unwrap();
    assert_eq!(s.tasks[&TaskId::from(SDK)].agent_id, Some("next".into()));
    exec(&mut s, Actor::System, Command::TellNode { task_id: SDK.into(), text: "Answer to your card question-0: Yes.".into(),
        from_user: true, answers: Some("question-0".into()) }).unwrap();
    assert!(s.lifecycle_journal[&TaskId::from(SDK)].iter().any(|record|
        matches!(record, LifecycleRecord::Told { answers: Some(card), .. } if card.0 == "question-0")));
}

/// A task created to wait for another one is waiting for that task, not for a slot, and is queued
/// until what it waits for lands.
#[test]
fn an_unstarted_task_that_waits_for_another_waits_for_tasks_not_for_a_slot() {
    let mut s = DomainState::new("epoch");
    super::lifecycle_tests::must(&mut s, user(), Command::CreateRequest { request_id: "r".into(), body: "Build it".into(), auto_merge: false, maintenance: false, message: false });
    super::lifecycle_tests::must(&mut s, user(), Command::TitleRequest { request_id: "r".into(), title: "Build it".into() });
    for (id, after) in [("first", vec![]), ("second", vec!["first"])] {
        super::lifecycle_tests::must(&mut s, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: id.into(), request_id: "r".into(), title: id.into(), agent_id: None, review_prs: false,
            dependencies: after.into_iter().map(TaskId::from).collect(), stack: None, launch: Some(crate::LaunchPlan::new("node", "/tmp")),
        });
    }
    let second = TaskId::from("second");
    assert_eq!(s.tasks[&second].state, TaskState::WaitingDependency);
    let index = ReadIndex::build(&s);
    assert_eq!(situation(&index, &second), Situation::Waiting(WaitsFor::Tasks));
    assert_eq!(index.task(&second).and_then(TaskReading::tally), Some(Tally::Queued));
    assert_eq!(situation(&index, &"first".into()), Situation::Waiting(WaitsFor::Slot), "the task it waits for is the one in the queue");
    let owed = s.obligation_of(&second).expect("a live task owes something");
    assert_eq!((owed.party, owed.owed), (Party::Tasks, alondra_domain::Owed::Tasks));
}

#[test]
fn a_task_named_by_several_wait_lists_is_one_open_dependency() {
    let mut s = DomainState::new("epoch");
    super::lifecycle_tests::must(&mut s, user(), Command::CreateRequest { request_id: "r".into(), body: "Build it".into(), auto_merge: false, maintenance: false, message: false });
    super::lifecycle_tests::must(&mut s, user(), Command::TitleRequest { request_id: "r".into(), title: "Build it".into() });
    for (id, after) in [("first", vec![]), ("other", vec![]), ("second", vec!["first"])] {
        super::lifecycle_tests::must(&mut s, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: id.into(), request_id: "r".into(), title: id.into(), agent_id: None, review_prs: false,
            dependencies: after.into_iter().map(TaskId::from).collect(), stack: None, launch: Some(crate::LaunchPlan::new("node", "/tmp")),
        });
    }
    let second = TaskId::from("second");
    let task = s.tasks.get_mut(&second).unwrap();
    task.waiting_for_tasks.extend(["first".into(), "other".into()]);
    task.delivered_dependencies.insert("first".into());
    let index = ReadIndex::build(&s);
    let expected: Vec<TaskId> = vec!["first".into(), "other".into()];
    assert_eq!(index.task(&second).unwrap().open_dependencies, expected);
}
