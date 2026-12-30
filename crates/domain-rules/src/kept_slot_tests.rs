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

// spec: kept-slot/kept-slot/alondra-works-for-it
#[test]
fn a_task_whose_validation_waits_for_a_new_agent_keeps_its_slot() {
    let mut s = implementing();
    let item = ValidationItem { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs: "sha256:1".into() };
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    assert_eq!(counted(&s, "t"), (1, Some(Tally::Working)));

    begin(&mut s, "stage-2").unwrap();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 2, resumes: false, ended_work: vec![], by_alondra: true, end: None });

    assert!(t(&s, "t").owns_slot(), "no agent runs and the slot is still its own");
    assert_eq!(counted(&s, "t"), (1, Some(Tally::Working)));
}

// spec: kept-slot/kept-slot/merge-keeps-the-slot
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
    assert_eq!(counted(&s, "t"), (0, Some(Tally::Inbox)), "it lends its slot while the user reviews it");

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
    must(s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    must(s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) });
    if !t(s, "t").over() {
        must(s, Actor::System, Command::RecordTaskCleanup { task_id: "t".into() });
    }
}

// spec: kept-slot/kept-slot/end-frees-the-slot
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

// spec: kept-slot/kept-slot/stored-state-without-slots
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

/// Node `a` with two open tasks: `paused`, whose pause it holds, and `other`, in a turn.
fn node_with_two_tasks(paused: &str, other: &str) -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, paused, "a");
    sdk_turn(&mut s, other, "b");
    must(&mut s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Paused {
        pause: Pause { reason: PauseReason::ByUser, since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } });
    s.tasks.get_mut(&other.into()).unwrap().agent_id = Some("a".into());
    let mut journal = s.lifecycle_journal.get(&other.into()).unwrap().to_vec();
    for record in &mut journal {
        if let LifecycleRecord::Admitted { node, .. } = record {
            *node = "a".into();
        }
    }
    s.lifecycle_journal.insert(other.into(), journal);
    s
}

/// Slots are settled, and the read index built, looking through the tasks once for every node.
/// `works_now` asks for the pause of one node by itself, and both answer the same whichever tasks
/// of the node are archived, closing or ended, and whichever of them holds the pause.
#[test]
fn slots_settled_for_every_node_at_once_match_asking_each_node_for_its_pause() {
    let states = [TaskState::Running, TaskState::Closing, TaskState::Cancelled];
    let (mut with_pause, mut without_pause) = (0, 0);
    for case in 0..144 {
        let (paused, other) = if case / 36 % 2 == 0 { ("t1", "t2") } else { ("t2", "t1") };
        let mut s = node_with_two_tasks(paused, other);
        for (id, state, archived) in [(paused, states[case % 3], case / 9 % 2 == 1), (other, states[case / 3 % 3], case / 18 % 2 == 1)] {
            let task = s.tasks.get_mut(&id.into()).unwrap();
            (task.state, task.archived, task.slot_since) = (state, archived, None);
        }
        if case / 72 == 1 {
            let ended = Task { id: "t3".into(), state: TaskState::Cancelled, archived: true, ..t(&s, other).clone() };
            s.tasks.insert("t3".into(), ended);
        }
        let described: Vec<_> = s.tasks.values().map(|task| (task.id.0.clone(), task.state, task.archived)).collect();
        let index = ReadIndex::build(&s);
        let works = [paused, other].map(|id| { let task = t(&s, id); !task.closing() && !task.over() && s.works_now(task) });
        let counted = [paused, other].map(|id| index.task(&id.into()).unwrap().uses_slot);
        let owns = [(paused, works[0]), (other, works[1])].map(|(id, works)| works && !t(&s, id).archived);
        if s.node_pause(&"a".into()).is_some() { with_pause += 1 } else if works[1] { without_pause += 1 }

        s.settle_slots(s.revision + 1);

        assert_eq!(counted[1], works[1], "the index counts {other} as its node works: {described:?}");
        assert!(!counted[0] || works[0], "the index counts {paused} only while its node works: {described:?}");
        assert_eq!([paused, other].map(|id| t(&s, id).owns_slot()), owns, "with {paused} paused: {described:?}");
    }
    assert!(with_pause > 0 && without_pause > 0, "{with_pause} cases paused, {without_pause} working");
}
