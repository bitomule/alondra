//! A plan opens with what changes, why and a block that shows it, or goes back to its agent.
use super::decision_tests::{answer, card_of};
use super::lifecycle_tests::{exec, last, must, node, sdk_turn, user, world};
use super::spec_tests::{proposal, running, specs_of, PARTIAL, PARTIAL_PATH};
use super::specs_tests::{changes, Mem};
use super::*;
use serde_json::json;

const POINTS: &str = "- [ ] Add the parser\n- [ ] Test it\n";
const TABLE: &str = "| Case | Now |\n|---|---|\n| Empty | Refused |";

fn present(s: &mut DomainState, plan: &str) {
    let card = CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, plan);
    must(s, Actor::System, Command::RecordDecisionRequest { task_id: "t".into(), generation: 1, epoch: 7, hold: Hold::Plan, tool: Some("ExitPlanMode".into()), input: json!({}),
        mcp_server: None, prompt: DecisionPrompt::Card { body: plan.into(), options: Hold::Plan.options_offering(false), card } });
}

fn without_specs() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    s
}

/// What the agent is told of a plan that created no card.
fn told(s: &DomainState, plan: &str) -> String {
    assert!(!s.interactions.contains_key(&InteractionId(card_of(7))), "a card for {plan:?}");
    match last(s, "t") {
        LifecycleRecord::DecidedByPolicy { decision: DecisionRecord::Deny { message }, .. } => message,
        other => panic!("{other:?} for {plan:?}"),
    }
}

fn denied(plan: &str) -> String {
    let mut s = without_specs();
    present(&mut s, plan);
    told(&s, plan)
}

fn shown(s: &DomainState) -> &str {
    &s.interactions[&InteractionId(card_of(7))].card.content.as_ref().expect("the card holds its plan").body
}

fn asks_for_the_opening(message: &str) -> bool {
    ["what changes", "why", "at least one block"].iter().all(|part| message.contains(part))
}

// spec: spec-summaries/plan/refused [unit]
#[test]
fn a_plan_without_its_opening_goes_back_to_its_agent() {
    let long = "a".repeat(401);
    for opening in [
        String::new(),
        "# Parser\n\n## Work".into(),
        format!("The parser changes.\n\n{TABLE}"),
        "The parser changes.\n\nIt is slow.".into(),
        format!("{TABLE}\n\nThe parser changes.\n\nIt is slow."),
        "The parser changes.\n\nIt is slow.\n\n```rust\nfn parse() {}\n```".into(),
        "The parser changes.\n\nIt is slow.\n\n```mermaid\npie\n  \"a\": 1\n```".into(),
        "The parser changes.\n\nIt is slow.\n\n- One\n- Two".into(),
        format!("{long}\n\nIt is slow.\n\n{TABLE}"),
    ] {
        let message = denied(&format!("{opening}\n\n{POINTS}"));
        assert!(asks_for_the_opening(&message) && !message.contains("no checklist"), "{opening:?}: {message}");
    }
}

// spec: spec-summaries/plan/block-after-the-checklist [unit]
#[test]
fn a_block_after_the_first_point_does_not_open_the_plan() {
    assert!(asks_for_the_opening(&denied(&format!("The parser changes.\n\nIt is slow.\n\n{POINTS}\n{TABLE}\n"))));
}

// spec: spec-summaries/plan/accepted [unit]
#[test]
fn a_plan_with_its_opening_reaches_the_user_word_for_word() {
    let (what, why) = ("a".repeat(400), "b".repeat(400));
    for opening in [
        format!("{what}\n\n{why}\n\n{TABLE}"),
        format!("{what}\n\n{why}\n\n```mermaid\nflowchart LR\n  read --> parse\n```"),
        format!("{what}\n\n{why}\n\n![The parser](docs/parser.png)"),
        format!("{what}\n\n{why}\n\nNothing else changes."),
        format!("## What changes\n\n{what}\n\n## Why\n\n{why}\n\n## Cases\n\n{TABLE}"),
    ] {
        let mut s = without_specs();
        let plan = format!("{opening}\n\n{POINTS}");
        present(&mut s, &plan);
        assert_eq!(shown(&s), plan);
    }
}

// spec: spec-summaries/plan/words-not-read [unit]
#[test]
fn the_words_of_the_opening_are_never_read() {
    for (first, second) in [("Blue circles.", "Tall trees."), ("El analizador cambia.", "Es lento."), ("The parser changes.", "It is slow.")] {
        let mut s = without_specs();
        let plan = format!("{first}\n\n{second}\n\n{TABLE}\n\n{POINTS}");
        present(&mut s, &plan);
        assert_eq!(shown(&s), plan);
    }
}

// spec: spec-summaries/plan/both-missing [unit]
#[test]
fn a_plan_with_neither_opening_nor_checklist_hears_both_at_once() {
    let message = denied("Add the parser and test it.");
    assert!(asks_for_the_opening(&message) && message.contains("no checklist"), "{message}");
}

// spec: spec-summaries/plan/specs-open-it [unit]
#[test]
fn the_summary_of_the_proposed_specs_opens_the_plan() {
    let mut s = running(true);
    must(&mut s, node("a"), proposal(&[(PARTIAL_PATH, Some(PARTIAL))]));
    present(&mut s, POINTS);
    assert_eq!(shown(&s), POINTS);
}

// spec: spec-summaries/plan/specs-without-summary [unit]
#[test]
fn specs_with_no_summary_leave_the_opening_to_the_plan() {
    let mut none = running(true);
    must(&mut none, node("a"), Command::ProposeSpecs { task_id: "t".into(), level: SpecLevel::None, files: vec![], 
        check: crate::specs::check(&Mem::project(), &changes(&[]), &crate::specs::NoImages), summary: None });
    let mut older = running(true);
    must(&mut older, node("a"), proposal(&[(PARTIAL_PATH, Some(PARTIAL))]));
    older.tasks.get_mut(&TaskId::from("t")).unwrap().specs.draft.as_mut().unwrap().summary = None;
    for mut s in [none, older] {
        assert!(specs_of(&s).draft.is_some());
        present(&mut s, POINTS);
        assert!(asks_for_the_opening(&told(&s, POINTS)));
    }
}

// spec: spec-summaries/plan/stored-before [unit]
#[test]
fn a_plan_that_waited_before_this_rule_is_read_and_approved_as_it_was() {
    let mut s = without_specs();
    present(&mut s, &format!("The parser changes.\n\nIt is slow.\n\n{TABLE}\n\n{POINTS}"));
    let card = InteractionId(card_of(7));
    let mut stored = serde_json::to_value(&s.interactions[&card]).unwrap();
    stored["body"] = json!(POINTS);
    stored["card"]["content"]["body"] = json!(POINTS);
    s.interactions.insert(card.clone(), serde_json::from_value(stored).unwrap());
    assert_eq!(shown(&s), POINTS);
    exec(&mut s, user(), answer(&card.0, Hold::APPROVE, None)).unwrap();
    assert_eq!(last(&s, "t"), LifecycleRecord::Decided { card: card.0.as_str().into(), epoch: 7, decision: DecisionRecord::Allow });
    assert_eq!(s.checklists[&TaskId::from("t")].items.len(), 2);
}
