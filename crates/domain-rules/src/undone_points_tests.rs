//! A task whose delivery was accepted and merged closes with a point of its plan undone only when
//! the user says so, and that point is never recorded as done.
use super::lifecycle_tests::{assert_aggregate_rules, exec, must, node, sdk_turn, user, world};
use super::*;
use alondra_domain_model::close_problem::{MERGED_CLOSE, MergedUnproven, UNDONE_CLOSE, UNDONE_GO_ON};
use alondra_core::text::Lang;

const COUNT: &str = "Repeat the count two weeks after the release";
const SCHEDULED: &str = "It is scheduled for 15 January";

fn the(s: &DomainState) -> &Task {
    &s.tasks[&TaskId::from("t")]
}

fn point(item: &str, reason: &str) -> PointNotDone {
    PointNotDone { item: item.into(), reason: reason.into() }
}

fn cleanup(not_done: Vec<PointNotDone>) -> Command {
    Command::ConfirmCleanup { task_id: "t".into(), discard: vec![], not_done }
}

fn proof(points: impl Iterator<Item = u8>) -> Vec<ChecklistMark> {
    points.map(|n| ChecklistMark { item: n.to_string(), evidence: vec![Evidence { kind: EvidenceKind::Commit, value: "abcdef0".into(), detail: None }] }).collect()
}

fn present(id: &str, targets: Vec<DeliveryTarget>, checklist: Vec<ChecklistMark>) -> Command {
    Command::PresentResult { checklist, attachments: vec![], task_id: "t".into(), interaction_id: id.into(), body: "Done".into(),
        card: CardSpec::delivery("Done", &targets, true), targets, is_final: true, nothing_to_review: false }
}

fn report() -> Vec<DeliveryTarget> {
    vec![DeliveryTarget::Text { text: "Done".into() }]
}

fn ask_plan(s: &mut DomainState, epoch: u64, points: &str) {
    let body = format!("The count is repeated.\n\nThe user asked for it.\n\n| Case | Now |\n|---|---|\n| Count | Once |\n\n{points}");
    must(s, Actor::System, Command::RecordDecisionRequest {
        task_id: "t".into(), generation: 1, epoch, hold: Hold::Plan, tool: Some("ExitPlanMode".into()), input: serde_json::json!({}), mcp_server: None,
        prompt: DecisionPrompt::Card { body: body.clone(), options: Hold::Plan.options_offering(false),
            card: CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, body).into() },
    });
}

fn told(outcome: &CommandOutcome) -> Option<String> {
    outcome.effects.iter().find_map(|effect| match effect {
        DomainEffect::NotifyAgent { message, .. } => Some(message.clone()),
        _ => None,
    })
}

fn end_turn(s: &mut DomainState, turn: &str) {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: turn.into(), failure: None, failed: None });
}

/// Task `t`, in the turn node `a` runs after the merge: a plan of 8 points, the first `proved`
/// proved by the delivery of `example/repo#7`, which the user accepted and GitHub merged.
fn merged_with(proved: u8) -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let points = (1..=7).map(|n| format!("- [ ] Step {n}\n")).chain([format!("- [ ] {COUNT}\n")]).collect::<String>();
    ask_plan(&mut s, 5, &points);
    super::spec_tests::answer(&mut s, decision_card_id(&"t".into(), 1, 5), Hold::APPROVE, None).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 5 });
    must(&mut s, node("a"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "example/repo".into(),
        number: 7, head: "abcdef0".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&mut s, node("a"), Command::DeclarePostMergeWork { task_id: "t".into(), reason: Some("Repeat the count".into()), waits_for: vec![] });
    let pr = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: "abcdef0".into() }];
    must(&mut s, node("a"), present("final", pr.clone(), proof(1..=proved)));
    end_turn(&mut s, "turn-1");
    must(&mut s, user(), Command::AcceptDelivery { presentation_id: "final".into(), targets: pr });
    let merged = must(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: "abcdef0".into(), base: "main".into(), state: PrState::Merged,
        merged_head: Some("abcdef0".into()) });
    let text = told(&merged).expect("the node is told to go on after the merge");
    assert!(text.contains("not_done"), "it is told how to leave a point undone: {text}");
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text, from_user: false, answers: None });
    let input = s.lifecycle_of(&"t".into()).unwrap().pending_inputs().first().expect("the node has that input").as_str().to_owned();
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![
        RuntimeObservation::TurnStarted { turn: "turn-2".into(), input },
    ] });
    s
}

fn open_cards(s: &DomainState) -> Vec<&Interaction> {
    s.interactions.values().filter(|i| i.system_card == Some(SystemCard::MergedUnproven) && s.open(i)).collect()
}

fn asked(s: &DomainState) -> MergedUnproven {
    let cards = open_cards(s);
    assert_eq!(cards.len(), 1, "one card is open");
    MergedUnproven::from_body(&cards[0].body).unwrap()
}

/// `merged_with(7)`, with its node's turn over and the user in front of the card about point 8.
fn waiting_for_the_user() -> DomainState {
    let mut s = merged_with(7);
    must(&mut s, node("a"), cleanup(vec![point("8", SCHEDULED)]));
    end_turn(&mut s, "turn-2");
    s
}

fn answer(s: &mut DomainState, option: &str, written: Option<&str>) -> CommandOutcome {
    let card = open_cards(s)[0].id.clone();
    let inputs = written.map(|text| (Hold::NOTE.to_owned(), InputValue::Text(text.into()))).into_iter().collect();
    must(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: option.into(), inputs })
}

// spec: task-close/undone-points/the-agent-names-the-undone-point-and-the-user-gets-one-card
#[test]
fn an_accepted_and_merged_task_asks_the_user_about_the_point_it_will_not_do() {
    let mut s = merged_with(7);
    let outcome = must(&mut s, node("a"), cleanup(vec![point("8", SCHEDULED)]));
    assert!(outcome.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyUser { .. })));
    let card = asked(&s);
    for lang in [Lang::En, Lang::Es] {
        assert!(card.detail(lang).contains(COUNT) && card.detail(lang).contains(SCHEDULED), "{}", card.detail(lang));
    }
    assert_eq!(card.options().iter().map(|option| option.label.as_str()).collect::<Vec<_>>(), ["Close without doing it", "Go on with the task"]);
    assert_eq!(the(&s).state, TaskState::NeedsYou);
    assert_eq!(the(&s).wrap_up.cleaned_at, None, "nothing closes before the user answers");
    assert!(the(&s).wrap_up.left_undone.is_empty(), "nothing is recorded before the user answers");
    end_turn(&mut s, "turn-2");
    assert!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().is_empty(), "the node is not woken while the user decides");
    assert_eq!(the(&s).state, TaskState::NeedsYou);
    assert_aggregate_rules(&s);
}

// spec: task-close/undone-points/the-user-s-answer-closes-the-task-or-sends-it-back-to-work
#[test]
fn closing_without_the_point_ends_the_task_with_its_delivery_and_never_marks_the_point_done() {
    let mut s = waiting_for_the_user();
    let marks = s.checklist_marks.clone();
    let outcome = answer(&mut s, UNDONE_CLOSE, None);
    assert_eq!(told(&outcome), None, "the node has nothing left to do");
    assert_eq!(the(&s).wrap_up.left_undone, [point("8", SCHEDULED)]);
    assert!(s.node_closing(the(&s)));
    must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) });
    assert_eq!(the(&s).state, TaskState::Done);
    assert_eq!(the(&s).final_presentation, Some("final".into()));
    assert_eq!(s.checklist_marks, marks, "the evidence is what the delivery proved");
    assert_eq!(s.unproved_checklist(the(&s)).iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["8"]);
    assert_aggregate_rules(&s);
}

// spec: task-close/undone-points/the-user-s-answer-closes-the-task-or-sends-it-back-to-work
#[test]
fn going_on_sends_the_node_back_with_what_the_user_wrote() {
    let mut s = waiting_for_the_user();
    let outcome = answer(&mut s, UNDONE_GO_ON, Some("Count it today"));
    let told = told(&outcome).expect("the node is told");
    assert!(told.contains(COUNT) && told.contains("Count it today"), "{told}");
    assert_eq!(the(&s).state, TaskState::Running);
    assert!(the(&s).wrap_up.left_undone.is_empty());
    assert_eq!(exec(&mut s, node("a"), cleanup(vec![])).unwrap_err().code, "checklist_incomplete");
    assert_aggregate_rules(&s);
}

// spec: task-close/undone-points/a-cleanup-that-does-not-account-for-the-undone-points-is-refused
#[test]
fn a_cleanup_accounts_for_every_pending_point_and_only_for_those() {
    let cases = [
        (vec![], "checklist_incomplete", &["7 “Step 7”", COUNT, "not_done"][..]),
        (vec![point("8", SCHEDULED)], "checklist_incomplete", &["7 “Step 7”"]),
        (vec![point("1", "No"), point("7", "No"), point("8", "No")], "checklist_already_done", &["point 1 "]),
        (vec![point("7", "No"), point("8", "No"), point("9", "No")], "checklist_unknown_item", &["point 9 "]),
        (vec![point("7", "No"), point("8", " ")], "invalid_input", &["point 8 "]),
        (vec![point("7", "No"), point("7", "No"), point("8", "No")], "checklist_unknown_item", &["point 7 "]),
    ];
    let mut s = merged_with(6);
    for (not_done, code, named) in cases {
        let before = s.clone();
        let error = exec(&mut s, node("a"), cleanup(not_done.clone())).unwrap_err();
        assert_eq!(error.code, code, "{not_done:?}");
        assert!(named.iter().all(|text| error.message.contains(text)), "{}", error.message);
        assert_eq!(s, before, "a refused cleanup changes nothing");
    }
    assert!(open_cards(&s).is_empty());
    must(&mut s, node("a"), cleanup(vec![point("7", "No"), point("8", "No")]));
    assert_eq!(asked(&s).options()[0].label, "Close without doing them");
}

// spec: task-close/undone-points/a-plan-presented-after-the-acceptance-is-answered-with-the-way-out
#[test]
fn a_plan_after_the_acceptance_is_denied_with_the_way_out() {
    let mut s = merged_with(7);
    ask_plan(&mut s, 9, "- [ ] Step 1\n");
    assert!(!s.interactions.contains_key(&decision_card_id(&"t".into(), 1, 9)));
    let told = s.lifecycle_journal[&TaskId::from("t")].iter().find_map(|record| match record {
        LifecycleRecord::DecidedByPolicy { epoch: 9, decision: DecisionRecord::Deny { message } } => Some(message.clone()),
        _ => None,
    }).expect("the plan is denied");
    assert!(["cleanup_done", "not_done", "reason", "8 “Repeat the count"].iter().all(|text| told.contains(text)), "{told}");
}

// spec: task-close/undone-points/the-same-call-sent-again-keeps-the-one-card
#[test]
fn the_same_points_sent_again_keep_the_card_and_other_words_replace_it() {
    let mut s = merged_with(7);
    must(&mut s, node("a"), cleanup(vec![point("8", SCHEDULED)]));
    let first = open_cards(&s)[0].id.clone();
    assert_eq!(exec(&mut s, node("a"), cleanup(vec![point("8", SCHEDULED)])).unwrap_err().code, "ask_already_open");
    assert_eq!(open_cards(&s).iter().map(|card| &card.id).collect::<Vec<_>>(), [&first]);
    must(&mut s, node("a"), cleanup(vec![point("8", "The release was withdrawn")]));
    assert_eq!(asked(&s).undone[0].reason, "The release was withdrawn");
    assert_ne!(open_cards(&s)[0].id, first);
}

// spec: task-close/undone-points/the-card-leaves-when-the-point-is-proved
#[test]
fn a_final_result_that_proves_the_point_withdraws_the_card() {
    let mut s = merged_with(7);
    must(&mut s, node("a"), cleanup(vec![point("8", SCHEDULED)]));
    assert_eq!(exec(&mut s, node("a"), present("still-7", report(), proof(1..=7))).unwrap_err().code, "checklist_incomplete");
    assert_eq!(open_cards(&s).len(), 1, "a refused result leaves the card");
    must(&mut s, node("a"), present("proved", report(), proof(1..=8)));
    assert!(open_cards(&s).is_empty());
    assert_eq!(the(&s).state, TaskState::ForYourReview);
    assert_aggregate_rules(&s);
}

// spec: task-close/undone-points/the-card-leaves-when-another-task-takes-the-point
#[test]
fn a_point_given_to_another_task_withdraws_the_card_and_its_node_is_told() {
    let mut s = waiting_for_the_user();
    let given = must(&mut s, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(),
        task_id: "t-b".into(), request_id: "r".into(), title: "Repeat the count".into(), agent_id: None, review_prs: false,
        dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")), continues: None,
        plan_items: Some(PlanItems { from_task: "t".into(), items: vec!["8".into()] }) });
    let points = |task: &str| s.checklists[&TaskId::from(task)].items.iter().map(|item| item.id.clone()).collect::<Vec<_>>();
    assert_eq!(points("t-b"), ["8"]);
    assert_eq!(points("t"), ["1", "2", "3", "4", "5", "6", "7"]);
    assert!(open_cards(&s).is_empty(), "the user is not asked about a point the task no longer holds");
    let text = told(&given).expect("the node is told, or its task stands still");
    assert!(text.contains("Another task has taken points") && text.contains("cleanup_done"), "{text}");
    must(&mut s, node("a"), cleanup(vec![]));
    assert!(s.node_closing(the(&s)), "it closes with the points it kept");
    assert_aggregate_rules(&s);
}

#[test]
fn a_message_of_the_user_withdraws_the_card() {
    let mut s = waiting_for_the_user();
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Count it now".into(), from_user: true, answers: None });
    assert!(open_cards(&s).is_empty());
    assert_ne!(the(&s).state, TaskState::NeedsYou);
    assert_aggregate_rules(&s);
}

// spec: task-close/undone-points/the-user-can-be-asked-again-after-going-on
#[test]
fn the_node_can_ask_again_after_the_user_went_on() {
    let mut s = merged_with(7);
    must(&mut s, node("a"), cleanup(vec![point("8", SCHEDULED)]));
    answer(&mut s, UNDONE_GO_ON, None);
    assert!(open_cards(&s).is_empty());
    must(&mut s, node("a"), cleanup(vec![point("8", "The release was withdrawn")]));
    assert_eq!(asked(&s).undone[0].reason, "The release was withdrawn");
}

// spec: task-close/undone-points/a-reopened-task-owes-the-point-again
#[test]
fn a_reopened_task_owes_the_point_again() {
    let mut s = waiting_for_the_user();
    answer(&mut s, UNDONE_CLOSE, None);
    must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) });
    must(&mut s, user(), Command::ReopenTask { task_id: "t".into() });
    assert!(the(&s).wrap_up.left_undone.is_empty());
    assert_eq!(s.checklist_owed(the(&s)).len(), 8);
    must(&mut s, Actor::Orchestrator { generation: 0 }, Command::AssignTask { task_id: "t".into(), agent_id: "b".into(), model: None });
    assert_eq!(exec(&mut s, node("b"), present("again", report(), proof(1..=7))).unwrap_err().code, "checklist_incomplete");
}

// spec: task-close/undone-points/a-paused-task-closed-with-unproven-points-records-them-as-not-done
#[test]
fn closing_a_paused_task_records_its_unproven_points() {
    let mut s = super::task_close_tests::unproven();
    answer(&mut s, MERGED_CLOSE, None);
    assert_eq!(the(&s).wrap_up.left_undone, [point("2", ""), point("3", "")]);
    must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: Some("a".into()) });
    assert_eq!(the(&s).state, TaskState::Done);
}
