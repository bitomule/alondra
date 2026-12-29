//! Changes the user asks of the agent on an element of a waiting plan or delivery: kept with the
//! task until they are sent together or dropped by approving.
use super::lifecycle_tests::{deliver, exec, must, node, task, user, world};
use super::spec_tests::answer;
use super::task_flow_tests::{approved, plan_card, plan_id, proposal, proposed, refunds, the, FULL};
use super::several_prs_tests as prs;
use super::*;
use crate::probata_map::ProbataMap;
use std::collections::BTreeMap;
use crate::requested_changes::MAX_REQUESTED_CHANGES;

const ELEMENT: &str = "scenario:billing.refunds/full";
const TITLE: &str = "Full refund";

fn ask(s: &mut DomainState, id: &str, element: &str, title: &str, text: &str) -> Result<CommandOutcome, DomainError> {
    exec(s, user(), Command::AskRequestedChange { task_id: "t".into(), change_id: id.into(), element: element.into(), title: title.into(), text: text.into(), at: 1_000 })
}
fn held(s: &DomainState) -> Vec<RequestedChange> {
    the(s, "t").specs.requested.0
}
fn ids(s: &DomainState) -> Vec<String> {
    held(s).into_iter().map(|change| change.id).collect()
}
fn send(s: &mut DomainState) -> Result<CommandOutcome, DomainError> {
    exec(s, user(), Command::SendRequestedChanges { task_id: "t".into(), change_ids: ids(s) })
}
fn refusal(result: Result<CommandOutcome, DomainError>) -> String {
    result.expect_err("it was refused").message
}
/// What the user wrote on the card when they answered it.
fn answered_text(s: &DomainState, card: &InteractionId) -> (String, String) {
    let InteractionPayload::Question { answer: Some(answer), .. } = &s.interactions[card].payload else { panic!("the card was not answered") };
    let Some(InputValue::Text(text)) = answer.inputs.get(ANSWER_TEXT) else { panic!("the answer holds no text") };
    (answer.option_id.clone(), text.clone())
}
/// The plan of the task presented again, at its next turn.
fn second_plan() -> (Command, InteractionId) {
    let Command::RecordDecisionRequest { task_id, generation, hold, tool, input, mcp_server, prompt, .. } = plan_card() else { unreachable!() };
    (Command::RecordDecisionRequest { task_id: task_id.clone(), generation, epoch: 8, hold, tool, input, mcp_server, prompt }, decision_card_id(&task_id, generation, 8))
}
fn dropping(take: Command) -> Command {
    Command::DroppingRequestedChanges { take: Box::new(take) }
}
fn delivered() -> DomainState {
    let mut s = world();
    task(&mut s, "t", Some("a"));
    deliver(&mut s, "t", "a", "d1");
    s
}

// spec: requested-changes/requested-changes/kept [unit]
#[test]
fn a_requested_change_is_kept_with_its_element_and_survives_a_restart() {
    let mut s = proposed();
    must(&mut s, user(), Command::AskRequestedChange { task_id: "t".into(), change_id: "c1".into(), element: ELEMENT.into(), title: TITLE.into(), text: "What if a partial refund already exists?".into(), at: 1_000 });
    let [change] = held(&s).try_into().expect("one change");
    assert_eq!((change.element.as_str(), change.title.as_str(), change.text.as_str(), change.user_id.as_str(), change.at), (ELEMENT, TITLE, "What if a partial refund already exists?", "u", 1_000));
    let restarted: DomainState = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    assert_eq!(held(&restarted), vec![change]);
}

// spec: requested-changes/requested-changes/older-state-reads [unit]
#[test]
fn a_state_written_before_requested_changes_existed_reads_with_none() {
    let s = proposed();
    let mut value = serde_json::to_value(&s).unwrap();
    assert!(value["tasks"]["t"]["specs"].get("requested").is_none(), "an empty list is not written");
    value["tasks"]["t"]["specs"].as_object_mut().unwrap().remove("requested");
    let mut older: DomainState = serde_json::from_value(value).unwrap();
    assert!(held(&older).is_empty());
    answer(&mut older, plan_id(), Hold::APPROVE, None).expect("the plan can be approved as before");
}

// spec: requested-changes/requested-changes/edited [unit]
// spec: requested-changes/requested-changes/removed [unit]
#[test]
fn a_waiting_change_can_be_edited_and_removed() {
    let mut s = proposed();
    must(&mut s, user(), Command::AskRequestedChange { task_id: "t".into(), change_id: "c1".into(), element: ELEMENT.into(), title: TITLE.into(), text: "What if a partial refund already exists?".into(), at: 1 });
    must(&mut s, user(), Command::EditRequestedChange { task_id: "t".into(), change_id: "c1".into(), text: "And if two arrive at once?".into() });
    assert_eq!(held(&s).iter().map(|change| change.text.as_str()).collect::<Vec<_>>(), ["And if two arrive at once?"]);
    must(&mut s, user(), Command::RemoveRequestedChange { task_id: "t".into(), change_id: "c1".into() });
    assert!(held(&s).is_empty());
}

// spec: requested-changes/requested-changes/several-at-once [unit]
#[test]
fn two_clients_add_changes_to_the_same_element_and_neither_replaces_the_other() {
    let mut s = proposed();
    ask(&mut s, "terminal-1", ELEMENT, TITLE, "From the terminal").unwrap();
    ask(&mut s, "iphone-1", ELEMENT, TITLE, "From the iPhone").unwrap();
    assert_eq!(ids(&s), ["terminal-1", "iphone-1"]);
    assert_eq!(the(&s, "t").specs.requested.on(ELEMENT).count(), 2);
}

// spec: requested-changes/requested-changes/sent-together [unit]
#[test]
fn sending_answers_the_card_once_with_every_change() {
    let mut s = proposed();
    ask(&mut s, "c1", ELEMENT, "Two refunds at the same time", "What if a partial refund already exists?").unwrap();
    ask(&mut s, "c2", "passage:Point 2", "Point 2", "Split this point in two").unwrap();
    must(&mut s, user(), Command::SendRequestedChanges { task_id: "t".into(), change_ids: vec!["c1".into(), "c2".into()] });
    let (option, text) = answered_text(&s, &plan_id());
    assert_eq!(option, Hold::REQUEST_CHANGES);
    assert_eq!(text, "1. On the scenario “Two refunds at the same time” (billing.refunds/full): What if a partial refund already exists?\n2. On “Point 2”: Split this point in two");
    assert!(held(&s).is_empty());
}

// spec: requested-changes/requested-changes/sent-once [unit]
#[test]
fn sending_twice_answers_once() {
    let mut s = proposed();
    ask(&mut s, "c1", ELEMENT, TITLE, "One").unwrap();
    ask(&mut s, "c2", ELEMENT, TITLE, "Two").unwrap();
    let sending = Command::SendRequestedChanges { task_id: "t".into(), change_ids: vec!["c1".into(), "c2".into()] };
    must(&mut s, user(), sending.clone());
    let answer_after_one = answered_text(&s, &plan_id());
    assert_eq!(refusal(exec(&mut s, user(), sending)), "These changes were already sent");
    assert_eq!(answered_text(&s, &plan_id()), answer_after_one);
}

// spec: requested-changes/requested-changes/kept-across-a-new-plan [unit]
#[test]
fn a_new_plan_of_the_task_keeps_the_waiting_changes() {
    let mut s = proposed();
    ask(&mut s, "c1", ELEMENT, TITLE, "One").unwrap();
    ask(&mut s, "c2", ELEMENT, TITLE, "Two").unwrap();
    answer(&mut s, plan_id(), Hold::REQUEST_CHANGES, Some("Changes")).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    must(&mut s, node("a"), proposal(&refunds()));
    let (again, card) = second_plan();
    must(&mut s, Actor::System, again);
    assert_eq!(ids(&s), ["c1", "c2"]);
    assert!(matches!(s.interactions[&card].payload, InteractionPayload::Question { answer: None, .. }), "the new plan waits");
}

// spec: requested-changes/requested-changes/orphaned [unit]
#[test]
fn a_change_whose_element_is_gone_is_kept_marked_and_sent_with_its_title() {
    let mut s = proposed();
    ask(&mut s, "c1", ELEMENT, TITLE, "What if a partial refund already exists?").unwrap();
    ask(&mut s, "c2", "scenario:billing.refunds/stands-alone", "Billing uses no other component", "Keep it").unwrap();
    answer(&mut s, plan_id(), Hold::REQUEST_CHANGES, Some("Changes")).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    must(&mut s, node("a"), proposal(&without_full()));
    let marked: Vec<(String, bool)> = held(&s).into_iter().map(|change| (change.id, change.orphaned)).collect();
    assert_eq!(marked, [("c1".to_owned(), true), ("c2".to_owned(), false)]);
    assert_eq!(held(&s)[0].title, TITLE);
    let (again, card) = second_plan();
    must(&mut s, Actor::System, again);
    must(&mut s, user(), Command::SendRequestedChanges { task_id: "t".into(), change_ids: vec!["c1".into()] });
    let InteractionPayload::Question { answer: Some(sent), .. } = &s.interactions[&card].payload else { panic!("answered") };
    let Some(InputValue::Text(text)) = sent.inputs.get(ANSWER_TEXT) else { panic!("text") };
    assert!(text.contains("“Full refund”"), "{text}");
}

fn without_full() -> String {
    let without = refunds().replace("  @id:full\n  Scenario: Full refund\n    Given a paid order of 30 EUR\n    When the order is refunded\n    Then the customer receives 40 EUR\n\n", "");
    assert_ne!(without, refunds(), "the proposal drops the scenario");
    without
}

// spec: requested-changes/requested-changes/orphan-found-again [unit]
#[test]
fn an_orphaned_change_whose_element_comes_back_is_no_longer_orphaned() {
    let mut s = proposed();
    ask(&mut s, "c1", ELEMENT, TITLE, "What if a partial refund already exists?").unwrap();
    answer(&mut s, plan_id(), Hold::REQUEST_CHANGES, Some("Changes")).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    must(&mut s, node("a"), proposal(&without_full()));
    assert!(held(&s)[0].orphaned);
    must(&mut s, node("a"), proposal(&refunds()));
    assert_eq!(held(&s).into_iter().map(|change| (change.id, change.orphaned)).collect::<Vec<_>>(), [("c1".to_owned(), false)]);
}

/// The refunds proposed again in a Probata project, whose reading holds `rules`.
fn read_by_probata(rules: serde_json::Value) -> Command {
    let Command::ProposeSpecs { task_id, level, files, mut check, summary } = proposal(&refunds()) else { unreachable!() };
    check.probata = Some(Box::new(ProbataMap { views: serde_json::json!({ "views": rules }), ..ProbataMap::default() }));
    Command::ProposeSpecs { task_id, level, files, check, summary }
}

// spec: requested-changes/requested-changes/orphaned [unit]
// spec: requested-changes/requested-changes/orphan-found-again [unit]
#[test]
fn a_change_is_orphaned_while_the_probata_reading_loses_its_scenario() {
    let at_once = |change: &str| serde_json::json!([{ "view": "rule", "parent": "billing/partial", "ref": "billing/partial/at-once", "change": change }]);
    let mut s = proposed();
    ask(&mut s, "c1", "scenario:billing/partial/at-once", "Two refunds at the same time", "One").unwrap();
    answer(&mut s, plan_id(), Hold::REQUEST_CHANGES, Some("Changes")).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    for (rules, orphaned) in [(at_once("new"), false), (serde_json::json!([]), true), (at_once("changed"), false), (at_once("removed"), true)] {
        must(&mut s, node("a"), read_by_probata(rules.clone()));
        assert_eq!(held(&s).iter().map(|change| (change.id.as_str(), change.orphaned)).collect::<Vec<_>>(), [("c1", orphaned)], "{rules}");
    }
}

// spec: requested-changes/requested-changes/approve-with-unsent [unit]
#[test]
fn approving_with_unsent_changes_needs_the_choice_to_drop_them() {
    let mut s = proposed();
    for n in 1..=3 {
        ask(&mut s, &format!("c{n}"), ELEMENT, TITLE, "Change").unwrap();
    }
    let refused = refusal(answer(&mut s, plan_id(), Hold::APPROVE, None));
    assert_eq!(refused, "3 requested changes were not sent: send them, or say to drop them");
    assert_eq!(held(&s).len(), 3, "the plan is not approved and the changes wait");
    assert!(the(&s, "t").specs.approved.is_none());
    must(&mut s, user(), dropping(Command::AnswerQuestion { interaction_id: plan_id(), option_id: Hold::APPROVE.into(), attachments: vec![], inputs: BTreeMap::new() }));
    assert!(held(&s).is_empty());
    assert!(the(&s, "t").specs.approved.is_some(), "the plan is approved");
    assert_eq!(answered_text_option(&s, &plan_id()), Hold::APPROVE);
}
fn answered_text_option(s: &DomainState, card: &InteractionId) -> String {
    let InteractionPayload::Question { answer: Some(answer), .. } = &s.interactions[card].payload else { panic!("the card was not answered") };
    answer.option_id.clone()
}

// spec: requested-changes/requested-changes/delivery-has-its-own [unit]
#[test]
fn a_final_delivery_keeps_its_own_changes() {
    let mut s = delivered();
    s.tasks.get_mut(&"t".into()).unwrap().specs = approved().tasks[&"t".into()].specs.clone();
    ask(&mut s, "c1", "scenario:billing.refunds/full", TITLE, "What if a partial refund already exists?").unwrap();
    send(&mut s).unwrap();
    let InteractionPayload::Delivery { feedback, .. } = &s.interactions[&InteractionId::from("d1")].payload else { panic!("a delivery") };
    let [sent] = feedback.as_slice() else { panic!("one answer") };
    assert_eq!(sent.instruction, Instruction::Changes);
    assert!(sent.body.contains("What if a partial refund already exists?"), "{}", sent.body);
    assert!(held(&s).is_empty());
    assert!(the(&s, "t").specs.draft.is_none() && the(&s, "t").specs.approved.is_some(), "the approved plan stays approved");
}

// spec: requested-changes/requested-changes/limits [unit]
#[test]
fn requested_changes_have_limits() {
    let mut s = proposed();
    for n in 0..MAX_REQUESTED_CHANGES {
        ask(&mut s, &format!("c{n}"), ELEMENT, TITLE, "Change").unwrap();
    }
    assert_eq!(refusal(ask(&mut s, "more", ELEMENT, TITLE, "One more")), "At most 100 requested changes wait at once: send them first");
    assert_eq!(held(&s).len(), 100);
    let mut empty = proposed();
    assert_eq!(refusal(ask(&mut empty, "c", ELEMENT, TITLE, "")), "Write what should change");
    assert_eq!(refusal(ask(&mut empty, "c", ELEMENT, TITLE, &"x".repeat(4_001))), "A requested change holds at most 4,000 characters");
    assert!(held(&empty).is_empty());
    ask(&mut empty, "c", ELEMENT, TITLE, &"x".repeat(4_000)).unwrap();
}

// spec: requested-changes/requested-changes/dropped-when-the-task-ends [unit]
#[test]
fn a_task_that_ends_drops_its_waiting_changes() {
    let mut s = proposed();
    ask(&mut s, "c1", ELEMENT, TITLE, "One").unwrap();
    ask(&mut s, "c2", ELEMENT, TITLE, "Two").unwrap();
    must(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None });
    assert!(held(&s).is_empty());
    let _ = FULL;
}

const FIRST: &str = "github.com/example/repo#7";
const SECOND: &str = "github.com/example/repo#8";

pub(super) fn accepting(targets: &[DeliveryTarget]) -> Command {
    Command::AcceptDelivery { presentation_id: "d1".into(), targets: targets.to_vec() }
}
pub(super) fn merging(number: u64) -> Command {
    Command::AuthorizeMerge {
        authorization_id: format!("auth-{number}").into(), presentation_id: "d1".into(), pr_id: hosted_pr_id("github.com", "example/repo", number),
        expected_head: prs::FIRST_HEAD.into(), method: MergeMethod::Squash, despite_pending_message: false,
    }
}
fn approving_the_plan(targets: &[DeliveryTarget]) -> Command {
    Command::DecideProposedPlan { presentation_id: "d1".into(), targets: targets.to_vec(), choice: PlanChoice::Implement }
}
fn ask_some(s: &mut DomainState, n: usize) {
    for n in 1..=n {
        must(s, user(), Command::AskRequestedChange { task_id: "t".into(), change_id: format!("c{n}"), element: ELEMENT.into(), title: TITLE.into(), text: format!("Unsent change {n}"), at: 1 });
    }
}
/// A final delivery that waits for the user with `changes` requested: its PRs, or a text with a plan.
pub(super) fn waiting_delivery(numbers: &[u64], plan: bool, changes: usize) -> (DomainState, Vec<DeliveryTarget>) {
    let mut s = prs::at_work();
    for number in numbers {
        prs::register(&mut s, "example/repo", *number, prs::FIRST_HEAD);
    }
    let targets: Vec<DeliveryTarget> = if numbers.is_empty() {
        vec![DeliveryTarget::Text { text: "Report".into() }]
    } else {
        numbers.iter().map(|number| prs::pr(&hosted_pr_id("github.com", "example/repo", *number).0, prs::FIRST_HEAD)).collect()
    };
    let mut present = prs::result("d1", targets.clone(), true);
    if let Command::PresentResult { card, .. } = &mut present {
        card.plan = plan.then(|| "- [ ] Index changes in the background\n".to_owned());
    }
    prs::must(&mut s, prs::node(), present);
    ask_some(&mut s, changes);
    (s, targets)
}
fn accepted(s: &DomainState) -> bool {
    matches!(&s.interactions[&InteractionId::from("d1")].payload, InteractionPayload::Delivery { acceptance: Some(a), .. } if a.valid)
}
fn authorized(s: &DomainState) -> Vec<PrId> {
    s.merge_authorizations.values().filter(|a| a.valid).map(|a| a.pr_id.clone()).collect()
}

// spec: requested-changes/requested-changes/delivery-refused-with-unsent [unit]
#[test]
fn taking_a_final_delivery_as_good_with_unsent_changes_is_refused() {
    let (first, second) = (7, 8);
    let cases: [(&[u64], bool, fn(&[DeliveryTarget]) -> Command); 6] = [
        (&[], false, accepting),
        (&[first], false, accepting),
        (&[first], false, |_| merging(7)),
        (&[first, second], false, |_| merging(7)),
        (&[first, second], false, |_| merging(8)),
        (&[], true, approving_the_plan),
    ];
    for (numbers, plan, take) in cases {
        let (mut s, targets) = waiting_delivery(numbers, plan, 3);
        let requests = s.requests.len();
        let refused = prs::exec(&mut s, prs::user(), take(&targets)).expect_err("refused");
        assert!(refused.message.starts_with("3 requested changes were not sent"), "{numbers:?} {plan}: {}", refused.message);
        assert!(!accepted(&s), "{numbers:?} {plan}");
        assert!(authorized(&s).is_empty(), "{numbers:?} {plan}");
        assert_eq!(s.requests.len(), requests, "{numbers:?} {plan}");
        assert_eq!(held(&s).len(), 3, "{numbers:?} {plan}");
    }
}

// spec: requested-changes/requested-changes/delivery-dropping-unsent [unit]
#[test]
fn taking_a_final_delivery_as_good_saying_to_drop_the_changes_drops_them() {
    let (mut s, targets) = waiting_delivery(&[], false, 3);
    prs::must(&mut s, prs::user(), dropping(accepting(&targets)));
    assert!(accepted(&s) && held(&s).is_empty());

    for take in [accepting as fn(&[DeliveryTarget]) -> Command, |_| merging(7)] {
        let (mut s, targets) = waiting_delivery(&[7], false, 3);
        prs::must(&mut s, prs::user(), dropping(take(&targets)));
        assert_eq!(authorized(&s), [hosted_pr_id("github.com", "example/repo", 7)]);
        assert!(held(&s).is_empty());
    }

    let (mut s, targets) = waiting_delivery(&[], true, 3);
    let requests = s.requests.len();
    prs::must(&mut s, prs::user(), dropping(approving_the_plan(&targets)));
    assert_eq!(s.requests.len(), requests + 1, "one request is created for the plan");
    assert!(held(&s).is_empty());
}

// spec: requested-changes/requested-changes/dropped-for-every-pull-request [unit]
#[test]
fn dropping_the_changes_on_one_pull_request_drops_them_for_the_others() {
    let (mut s, _) = waiting_delivery(&[7, 8], false, 3);
    prs::must(&mut s, prs::user(), dropping(merging(7)));
    prs::must(&mut s, prs::user(), merging(8));
    assert_eq!(authorized(&s).len(), 2);
}

// spec: requested-changes/requested-changes/merged-on-github [unit]
#[test]
fn changes_waiting_when_the_last_pull_request_is_merged_on_github_go_with_the_task() {
    let (mut s, _) = waiting_delivery(&[7], false, 2);
    prs::observe(&mut s, FIRST, prs::FIRST_HEAD, PrState::Merged);
    prs::must(&mut s, Actor::System, Command::RecordNodeEnd { task_id: "t".into(), end: NodeEnd::Closed, agent_id: None });
    assert_eq!(the(&s, "t").state, TaskState::Done);
    assert!(held(&s).is_empty());
    let kept = serde_json::to_string(&(&s.lifecycle_journal, &s.interactions)).unwrap();
    assert!(!kept.contains("Unsent change"), "its agent received neither: {kept}");
}

// spec: requested-changes/requested-changes/merged-on-github-one-of-several [unit]
#[test]
fn changes_keep_waiting_while_another_pull_request_is_open() {
    let (mut s, _) = waiting_delivery(&[7, 8], false, 2);
    prs::observe(&mut s, FIRST, prs::FIRST_HEAD, PrState::Merged);
    assert_eq!(held(&s).len(), 2);
    let refused = prs::exec(&mut s, prs::user(), merging(8)).expect_err("refused");
    assert!(refused.message.starts_with("2 requested changes were not sent"), "{}", refused.message);
    assert_eq!(s.pull_requests[&PrId::from(SECOND)].state, PrState::Open);
}
