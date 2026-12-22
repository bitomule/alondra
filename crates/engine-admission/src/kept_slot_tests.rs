//! A task that got a slot owns it until it ends or waits for another task: it uses it while Alondra
//! does something for it, lends it while it waits for the user or is stopped, and goes on at once.
use super::command_slot_tests::*;
use super::tests::{finish, run, sample, start, world};
use super::*;
use crate::domain_runtime::DomainRuntime;
use alondra_domain_model::command_runs::CommandEnd;
use alondra_domain_model::{Actor, AgentId, CardSpec, Command, DeliveryTarget, ReadIndex, Recipient, RunningReason, Scope, SdkApiFailure, Tally};

fn agent(id: &str) -> Actor {
    Actor::Agent { agent_id: AgentId(format!("agent-{id}")) }
}

fn user() -> Actor {
    Actor::User { user_id: "u".into() }
}

fn owns(domain: &DomainRuntime, id: &str) -> bool {
    domain.state().unwrap().tasks[&TaskId::from(id)].owns_slot()
}

fn slot_since(domain: &DomainRuntime, id: &str) -> Option<alondra_domain_model::Revision> {
    domain.state().unwrap().tasks[&TaskId::from(id)].slot_since
}

fn tally(domain: &DomainRuntime, id: &str) -> Option<Tally> {
    ReadIndex::build(&domain.state().unwrap()).task(&id.into()).unwrap().tally()
}

/// With a limit of 1, «t-a» works on its own slot and a message waits for the node of «t-b».
fn one_works_and_one_waits() -> (super::tests::Home, Arc<DomainRuntime>) {
    let (home, domain) = world();
    limit(&domain, 1);
    create(&domain, "t-a", TaskPriority::Normal);
    create(&domain, "t-b", TaskPriority::Normal);
    start(&domain, "t-a", BASE);
    waits_for_its_turn(&domain, "t-b");
    assert!(!may_take_turn(&domain, "t-b", BASE));
    assert!(owns(&domain, "t-a") && !owns(&domain, "t-b"));
    (home, domain)
}

/// With a limit of 1, «t-a» lends its slot while it waits for the user's answer and «t-b» works.
fn one_lends_and_one_borrows() -> (super::tests::Home, Arc<DomainRuntime>) {
    let (home, domain) = world();
    limit(&domain, 1);
    create(&domain, "t-a", TaskPriority::Normal);
    create(&domain, "t-b", TaskPriority::Normal);
    start(&domain, "t-a", BASE);
    finish(&domain, "t-a", BASE);
    start(&domain, "t-b", BASE);
    assert_eq!(working(&domain), 1);
    (home, domain)
}

/// The user answers the question «t-a» asked, and the answer waits for its node.
fn user_answers(domain: &DomainRuntime) {
    let card = format!("q-t-a-{BASE}");
    run(domain, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone().into(), option_id: "yes".into(), inputs: Default::default() });
    run(domain, Actor::System, Command::TellNode { task_id: "t-a".into(), text: "Yes".into(), from_user: true, answers: Some(card.into()) });
}

/// `one_lends_and_one_borrows`, and «t-a» came back from the user's answer: 2 work of 1.
fn both_work() -> (super::tests::Home, Arc<DomainRuntime>) {
    let (home, domain) = one_lends_and_one_borrows();
    user_answers(&domain);
    assert!(may_take_turn(&domain, "t-a", BASE));
    turn_starts(&domain, "t-a", BASE);
    assert_eq!(working(&domain), 2);
    (home, domain)
}

fn asks_the_orchestrator(domain: &DomainRuntime) {
    let options = vec![alondra_domain_model::QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }];
    run(domain, agent("t-a"), Command::AskQuestion {
        attachments: vec![], interaction_id: "to-orchestrator".into(), scope: Scope::Task { task_id: "t-a".into() }, recipient: Recipient::Orchestrator,
        body: "Is the other task done?".into(), blocking: true, card: CardSpec::question("Is the other task done?", &options), options,
    });
    end_turn(domain, "t-a");
}

// spec: task-flow/kept-slot/alondra-works-for-it [unit]
#[test]
fn a_task_alondra_does_something_for_keeps_its_slot() {
    let waits_for_ci = |domain: &DomainRuntime| {
        hand_commands(domain, "t-a", "call-1", 1);
        command_starts(domain, "t-a", "call-1", 0);
        end_turn(domain, "t-a");
    };
    let stops_without_a_reason = |domain: &DomainRuntime| end_turn(domain, "t-a");
    let goes_on: [(&str, &dyn Fn(&DomainRuntime)); 3] =
        [("its command waits for CI", &waits_for_ci), ("Alondra owes it a message", &stops_without_a_reason), ("the orchestrator owes it an answer", &asks_the_orchestrator)];
    for (what, ends_turn) in goes_on {
        let (_home, domain) = one_works_and_one_waits();
        ends_turn(&domain);
        look(&domain, BASE + MIN);
        assert_eq!(working(&domain), 1, "{what}");
        assert!(!gave_slot(&domain, "t-b"), "{what}");
        assert_eq!((header(&domain), tally(&domain, "t-a")), (1, Some(Tally::Working)), "{what}");
    }
}

// spec: task-flow/kept-slot/user-wait-lends-the-slot [unit]
#[test]
fn a_task_that_waits_for_the_user_lends_its_slot() {
    let asks = |domain: &DomainRuntime| finish(domain, "t-a", BASE);
    let delivers = |domain: &DomainRuntime| {
        run(domain, agent("t-a"), Command::PresentResult {
            attachments: vec![], task_id: "t-a".into(), interaction_id: "report".into(), body: "Done".into(), is_final: true, nothing_to_review: false,
            targets: vec![DeliveryTarget::Text { text: "Done".into() }], checklist: vec![], card: CardSpec::delivery("Review the result", &[], true),
        });
        end_turn(domain, "t-a");
    };
    let waits: [(&str, &dyn Fn(&DomainRuntime)); 2] = [("a question", &asks), ("a delivery", &delivers)];
    for (what, ends_turn) in waits {
        let (_home, domain) = one_works_and_one_waits();
        ends_turn(&domain);
        look(&domain, BASE + MIN);
        assert!(gave_slot(&domain, "t-b"), "{what}");
        assert_eq!(working(&domain), 1, "{what}");
        assert_eq!(tally(&domain, "t-a"), Some(Tally::NeedsYou), "{what}");
        assert!(owns(&domain, "t-a"), "{what}");
    }
}

// spec: task-flow/kept-slot/stopped-task-lends-the-slot [unit]
#[test]
fn a_task_nobody_can_move_lends_its_slot() {
    let fails = |domain: &DomainRuntime, failure: SdkApiFailure| {
        let turn = domain.state().unwrap().lifecycle_of(&"t-a".into()).unwrap().turn().unwrap().as_str().to_owned();
        run(domain, Actor::System, Command::RecordTurnBoundary { task_id: "t-a".into(), generation: 1, turn, failure: Some(failure), failed: None });
    };
    let held = |domain: &DomainRuntime, reason: Reason| {
        assert!(domain.admission().hold_back(domain, "agent-t-a", reason, BASE));
        end_turn(domain, "t-a");
    };
    let limit_reached = |domain: &DomainRuntime| fails(domain, SdkApiFailure { error: "rate_limit".into(), status: Some(429), resets_at: Some(4_102_444_800), ..Default::default() });
    let provider_down = |domain: &DomainRuntime| fails(domain, SdkApiFailure { error: "overloaded_error".into(), status: Some(529), ..Default::default() });
    let paused = |domain: &DomainRuntime| domain.admission().pause_by_user(domain, "agent-t-a", BASE).unwrap();
    let memory = |domain: &DomainRuntime| held(domain, Reason::Memory);
    let disk = |domain: &DomainRuntime| held(domain, Reason::Disk);
    let stops: [(&str, &dyn Fn(&DomainRuntime)); 5] =
        [("the usage limit", &limit_reached), ("a pause by the user", &paused), ("memory", &memory), ("the disk", &disk), ("the provider", &provider_down)];
    for (what, stop) in stops {
        let (_home, domain) = one_works_and_one_waits();
        stop(&domain);
        assert_eq!(working(&domain), 0, "{what}");
        let queued = vec![];
        let state = domain.state().unwrap();
        let given = grant_turns(&*domain, &state, &mut domain.admission().lock(), queued, BASE);
        assert_eq!(given.given, [TaskId::from("t-b")], "{what}");
        assert_eq!(working(&domain), 1, "{what}");
        assert!(owns(&domain, "t-a"), "{what}");
    }
}

// spec: task-flow/kept-slot/answered-task-goes-on-at-once [unit]
#[test]
fn a_task_the_user_answers_goes_on_at_once_ahead_of_everything() {
    let (_home, domain) = one_lends_and_one_borrows();
    create(&domain, "t-h", TaskPriority::High);
    let high = Waiting { key: Key::Task("t-h".into()), priority: TaskPriority::High, resuming: false, since: 0 };
    assert!(domain.admission().ask(&*domain, high.clone(), BASE).is_err());

    user_answers(&domain);

    assert!(may_take_turn(&domain, "t-a", BASE), "it takes its turn in the same decision");
    assert_eq!(working(&domain), 2);
    assert!(matches!(domain.admission().ask(&*domain, high, BASE), Err(Hold::Slots { working: 2, limit: 1 })));
}

/// The gate's look and the node's owner may each be the first to see the answer: both leave the same
/// records.
#[test]
fn a_turn_that_goes_on_at_once_never_reads_as_waiting_whoever_looks_first() {
    for owner_first in [true, false] {
        let (_home, domain) = one_lends_and_one_borrows();
        user_answers(&domain);
        let before = domain.state().unwrap().revision;
        if owner_first {
            assert!(may_take_turn(&domain, "t-a", BASE));
        }
        look(&domain, BASE);
        assert!(domain.admission().gave_slot(&"t-a".into()));
        assert_eq!(domain.state().unwrap().revision, before, "the owner first: {owner_first}");
        assert_eq!(domain.state().unwrap().tasks[&TaskId::from("t-a")].slot.waits_since(), None, "the owner first: {owner_first}");
    }
}

/// Three tasks: the answered one is beyond the limit by the age of its slot, and still goes on.
#[test]
fn an_answered_task_whose_slot_is_not_the_oldest_goes_on_too() {
    let (_home, domain) = world();
    limit(&domain, 1);
    for id in ["t-old", "t-a", "t-b"] {
        create(&domain, id, TaskPriority::Normal);
    }
    start(&domain, "t-old", BASE);
    finish(&domain, "t-old", BASE);
    start(&domain, "t-a", BASE);
    finish(&domain, "t-a", BASE);
    start(&domain, "t-b", BASE);
    user_answers(&domain);
    look(&domain, BASE + MIN);
    assert!(owns(&domain, "t-a"));
    assert!(may_take_turn(&domain, "t-a", BASE + MIN));
}

/// Two tasks still wait for the user with older slots: the answered one, whose turn ends in a step of
/// Alondra's, keeps its slot, and the last to enter gives it back.
// spec: task-flow/kept-slot/borrower-gives-the-slot-back [unit]
#[test]
fn the_last_to_enter_gives_its_slot_back_whoever_else_lends_one() {
    let (_home, domain) = world();
    limit(&domain, 1);
    for id in ["t-old", "t-a", "t-b"] {
        create(&domain, id, TaskPriority::Normal);
    }
    start(&domain, "t-old", BASE);
    finish(&domain, "t-old", BASE);
    start(&domain, "t-a", BASE);
    finish(&domain, "t-a", BASE);
    start(&domain, "t-b", BASE);
    user_answers(&domain);
    assert!(may_take_turn(&domain, "t-a", BASE));
    turn_starts(&domain, "t-a", BASE);
    look(&domain, BASE);

    end_turn(&domain, "t-a");
    look(&domain, BASE + MIN);
    assert!(owns(&domain, "t-a"), "it got its slot before t-b");
    assert_eq!(tally(&domain, "t-a"), Some(Tally::Working));

    end_turn(&domain, "t-b");
    look(&domain, BASE + 2 * MIN);
    assert!(!owns(&domain, "t-b"));
    assert!(owns(&domain, "t-a"));
}

// spec: task-flow/kept-slot/resumed-task-goes-on-at-once [unit]
#[test]
fn a_task_the_user_resumes_goes_on_at_once() {
    let (_home, domain) = world();
    limit(&domain, 1);
    create(&domain, "t-a", TaskPriority::Normal);
    create(&domain, "t-b", TaskPriority::Normal);
    start(&domain, "t-a", BASE);
    domain.admission().pause_by_user(&*domain, "agent-t-a", BASE).unwrap();
    start(&domain, "t-b", BASE);
    look(&domain, BASE);
    assert_eq!(working(&domain), 1);

    assert!(domain.admission().resume_now(&*domain, "agent-t-a", BASE + MIN));
    look(&domain, BASE + MIN);

    assert!(domain.admission().paused(&*domain, "agent-t-a").is_none());
    assert_eq!(domain.admission().snapshot(&*domain, BASE + MIN).unwrap().working, 2);
}

// spec: task-flow/kept-slot/return-waits-for-memory-and-disk [unit]
#[test]
fn an_answered_task_whose_host_rested_waits_only_for_memory() {
    let (_home, domain) = one_lends_and_one_borrows();
    run(&domain, Actor::System, Command::RecordHostReleased { task_id: "t-a".into(), generation: 1 });
    sample(&domain, 3, BASE, BASE + MIN);
    user_answers(&domain);
    let waits = || domain.admission().waits_for_slot(&*domain, &domain.state().unwrap(), &"t-a".into());
    assert!(waits(), "its answer waits for the gate before any look recorded what holds it");

    look(&domain, BASE + MIN);
    assert!(!may_take_turn(&domain, "t-a", BASE + MIN));
    assert_eq!(domain.state().unwrap().tasks[&TaskId::from("t-a")].running_reason, Some(RunningReason::Memory));

    sample(&domain, 60, BASE + MIN, BASE + 4 * MIN);
    look(&domain, BASE + 4 * MIN);
    assert!(gave_slot(&domain, "t-a"), "it goes on with t-b at work and a limit of 1");
    assert!(!waits());
}

// spec: task-flow/kept-slot/borrower-gives-the-slot-back [unit]
#[test]
fn the_task_that_worked_meanwhile_gives_the_slot_back_at_its_next_pause() {
    let (_home, domain) = both_work();
    end_turn(&domain, "t-b");
    message(&domain, "t-b", "Carry on with your task");

    assert!(!may_take_turn(&domain, "t-b", BASE + MIN), "its message waits for its turn");
    assert!(!owns(&domain, "t-b"));
    assert_eq!(working(&domain), 1);
    assert_eq!(running_reason(&domain, "t-b"), Some(RunningReason::Turn));
}

// spec: task-flow/kept-slot/borrower-gives-the-slot-back [unit]
#[test]
fn the_task_that_worked_meanwhile_gives_the_slot_back_when_its_turn_ends_on_a_question_too() {
    let (_home, domain) = both_work();
    look(&domain, BASE + MIN);
    finish(&domain, "t-b", BASE);
    assert_eq!(working(&domain), 1);
    look(&domain, BASE + 2 * MIN);
    assert!(!owns(&domain, "t-b"));
    assert!(owns(&domain, "t-a"));
}

// spec: task-flow/kept-slot/borrower-is-not-cut [unit]
#[test]
fn nothing_the_borrower_runs_is_cut() {
    let (_home, domain) = both_work();
    hand_commands(&domain, "t-b", "call-1", 1);
    command_starts(&domain, "t-b", "call-1", 0);
    end_turn(&domain, "t-b");
    let since = slot_since(&domain, "t-b");
    look(&domain, BASE + MIN);
    assert_eq!(slot_since(&domain, "t-b"), since, "nobody asks it for the slot while its command runs");
    assert!(alondra_domain_model::runs_commands(&domain.state().unwrap().tasks[&TaskId::from("t-b")]));
    assert!(owns(&domain, "t-b"));

    command_ends(&domain, "t-b", "call-1", 0, exited());
    look(&domain, BASE + 2 * MIN);
    assert!(!owns(&domain, "t-b"));
}

// spec: task-flow/kept-slot/borrower-keeps-it-while-the-loan-lasts [unit]
#[test]
fn the_borrower_keeps_the_slot_while_the_lender_still_waits() {
    let (_home, domain) = one_lends_and_one_borrows();
    create(&domain, "t-c", TaskPriority::Normal);
    waits_for_its_turn(&domain, "t-c");
    assert!(!may_take_turn(&domain, "t-c", BASE));

    end_turn(&domain, "t-b");
    message(&domain, "t-b", "Carry on with your task");
    look(&domain, BASE + MIN);

    assert!(!gave_slot(&domain, "t-c"), "t-c waited longer and has no slot of its own");
    assert!(may_take_turn(&domain, "t-b", BASE + MIN));
}

// spec: task-flow/kept-slot/task-wait-frees-the-slot [unit]
// spec: task-flow/kept-slot/ended-task-wait-queues [unit]
#[test]
fn a_task_that_waits_for_another_frees_its_slot_and_queues_when_the_wait_ends() {
    let (_home, domain) = world();
    limit(&domain, 1);
    for id in ["t-a", "t-b", "t-c"] {
        create(&domain, id, TaskPriority::Normal);
    }
    start(&domain, "t-a", BASE);
    run(&domain, agent("t-a"), Command::WaitForTasks { task_id: "t-a".into(), tasks: [TaskId::from("t-c")].into() });
    assert!(owns(&domain, "t-a"), "its turn still runs");
    end_turn(&domain, "t-a");
    assert!(!owns(&domain, "t-a"));
    assert_eq!(working(&domain), 0);

    start(&domain, "t-b", BASE);
    run(&domain, user(), Command::CancelTask { task_id: "t-c".into(), reason: None });
    message(&domain, "t-a", "The task you waited for ended");
    look(&domain, BASE + MIN);
    assert!(!may_take_turn(&domain, "t-a", BASE + MIN));
    assert_eq!(running_reason(&domain, "t-a"), Some(RunningReason::Turn));
}

// spec: task-flow/kept-slot/restart-keeps-the-slot [unit]
#[test]
fn a_restart_takes_no_slot_away() {
    let (_home, domain) = world();
    limit(&domain, 1);
    create(&domain, "t-a", TaskPriority::Normal);
    create(&domain, "t-b", TaskPriority::Normal);
    runs_a_command(&domain, "t-a");
    waits_for_its_turn(&domain, "t-b");
    look(&domain, BASE);
    assert!(!gave_slot(&domain, "t-b"));
    let home = domain.home().to_path_buf();
    drop(domain);
    let domain = crate::wiring::open(&home).unwrap();
    limit(&domain, 1);

    command_ends(&domain, "t-a", "call-1", 0, CommandEnd::Cut);
    message(&domain, "t-a", "The commands you handed Alondra with run_command were cut");

    assert_eq!(working(&domain), 1);
    assert!(!may_take_turn(&domain, "t-b", BASE + MIN), "t-b still waits for a slot");
    assert!(may_take_turn(&domain, "t-a", BASE + MIN), "the turn of t-a goes on with its slot");
}
