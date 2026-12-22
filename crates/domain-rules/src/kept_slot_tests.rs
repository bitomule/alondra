//! A task owns its working slot until it ends or waits for another task: what the domain says of a
//! validation, a merge, an end and a state stored before tasks owned slots.
use super::lifecycle_tests::{must, node, sdk_turn, user, world};
use super::spec_tests::{begin, implementing};
use super::*;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn t<'a>(s: &'a DomainState, id: &str) -> &'a Task {
    &s.tasks[&TaskId::from(id)]
}

/// The tasks the gate counts, and what the task list counts `id` as.
fn counted(s: &DomainState, id: &str) -> (usize, Option<Tally>) {
    let index = ReadIndex::build(s);
    (index.slots().len(), index.task(&id.into()).unwrap().tally())
}

fn end_turn(s: &mut DomainState, id: &str) {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: id.into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
}

fn question(s: &mut DomainState, id: &str, agent: &str) {
    let options = vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }];
    must(s, node(agent), Command::AskQuestion {
        attachments: vec![], interaction_id: format!("q-{id}").into(), scope: Scope::Task { task_id: id.into() },
        recipient: Recipient::User, body: "Ship it?".into(), blocking: true, card: CardSpec::question("Ship it?", &options), options,
    });
}

// spec: task-flow/kept-slot/alondra-works-for-it [unit]
#[test]
fn a_task_whose_validation_waits_for_a_new_agent_keeps_its_slot() {
    let mut s = implementing();
    let item = ValidationItem { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs: "sha256:1".into() };
    must(&mut s, node("b"), Command::ReadyForValidation { task_id: "t".into(), head: HEAD.into(), items: vec![item], scope: vec![], unpassed: vec![] });
    assert_eq!(counted(&s, "t"), (1, Some(Tally::Working)));

    begin(&mut s, "stage-2").unwrap();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 2, resumes: false, ended_work: vec![], by_alondra: true });

    assert!(t(&s, "t").owns_slot(), "no agent runs and the slot is still its own");
    assert_eq!(counted(&s, "t"), (1, Some(Tally::Working)));
}

// spec: task-flow/kept-slot/merge-keeps-the-slot [unit]
#[test]
fn an_accepted_delivery_keeps_its_slot_while_alondra_merges_it() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let targets = || vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: "head1".into() }];
    must(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(), number: 1,
        head: "head1".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
    must(&mut s, node("a"), Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "t".into(), interaction_id: "final".into(), body: "Done".into(),
        targets: targets(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the result", &[], true),
    });
    end_turn(&mut s, "t");
    assert_eq!(counted(&s, "t"), (0, Some(Tally::NeedsYou)), "it lends its slot while the user reviews it");

    must(&mut s, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets: targets() });
    assert_eq!(counted(&s, "t"), (1, Some(Tally::Working)));
    assert_eq!(ReadIndex::build(&s).task(&"t".into()).unwrap().situation, Situation::Delivered(Delivery::Closing), "nothing is left for the user to review");

    must(&mut s, Actor::System, Command::ObservePrState {
        pr_id: "pr".into(), head: "head1".into(), base: "main".into(), state: PrState::Merged, merged_head: Some("head1".into()),
    });
    assert!(!t(&s, "t").over());
    assert_eq!(counted(&s, "t"), (1, Some(Tally::Working)));

    close(&mut s);
    assert_eq!(counted(&s, "t"), (0, None));
}

/// The closer stops the node of `t` and records that nothing of it is left.
fn close(s: &mut DomainState) {
    must(s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes: false, ended_work: vec![], by_alondra: true });
    must(s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) });
    if !t(s, "t").over() {
        must(s, Actor::System, Command::RecordTaskCleanup { task_id: "t".into() });
    }
}

// spec: task-flow/kept-slot/end-frees-the-slot [unit]
#[test]
fn a_task_that_ends_owns_no_slot() {
    let mut done = world();
    sdk_turn(&mut done, "t", "a");
    super::lifecycle_tests::deliver(&mut done, "t", "a", "report");
    end_turn(&mut done, "t");
    must(&mut done, user(), Command::AcceptDelivery { presentation_id: "report".into(), targets: vec![DeliveryTarget::Text { text: "Done".into() }] });
    assert!(t(&done, "t").owns_slot());
    close(&mut done);
    assert_eq!(t(&done, "t").state, TaskState::Done);

    let mut cancelled = world();
    sdk_turn(&mut cancelled, "t", "a");
    assert!(t(&cancelled, "t").owns_slot());
    must(&mut cancelled, user(), Command::CancelTask { task_id: "t".into(), reason: None });

    for s in [done, cancelled] {
        assert!(!t(&s, "t").owns_slot());
        assert_eq!(counted(&s, "t").0, 0);
    }
}

// spec: task-flow/kept-slot/stored-state-without-slots [unit]
#[test]
fn a_state_stored_before_tasks_owned_slots_gives_one_to_the_task_at_work() {
    let mut s = world();
    sdk_turn(&mut s, "t-a", "a");
    sdk_turn(&mut s, "t-b", "b");
    question(&mut s, "t-b", "b");
    end_turn(&mut s, "t-b");
    let mut stored = serde_json::to_value(&s).unwrap();
    for id in ["t-a", "t-b"] {
        assert!(stored["tasks"][id].as_object_mut().unwrap().remove("slot_since").is_some());
    }

    let mut read: DomainState = serde_json::from_value(stored).unwrap();
    read.derive_loaded_states();
    assert_eq!(counted(&read, "t-a"), (1, Some(Tally::Working)));

    must(&mut read, Actor::System, Command::RegisterAgent { agent_id: "c".into(), name: "c".into(), at: 0 });
    assert!(t(&read, "t-a").owns_slot());
    assert!(!t(&read, "t-b").owns_slot());
}
